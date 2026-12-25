//! Identifiers: the HL7 v2 types CX, XCN, EI and EIP, and FHIR `Identifier`.
//!
//! HL7 v2 says who gave out an identifier with a name (`HOSP`), a universal
//! ID (`1.2.3&ISO`) or both. In FHIR only the universal ID is a `system`. The
//! name is the organization that assigned it: `assigner.display`.

use super::coding_systems::{is_address, is_oid, is_uuid};
use super::site::SiteNames;
use crate::error::ConversionResult;
use crate::resources::common::*;
use vyna_hl7_core::Segment;
use vyna_hl7_core::field::SubComponent;
use vyna_hl7_terser::Terser;

/// Identifier systems of the FHIR registry with an address of their own:
/// address, OID.
/// <https://hl7.org/fhir/R4/identifier-registry.html>
const REGISTRY: &[(&str, &str)] = &[
    (US_NPI, "2.16.840.1.113883.4.6"),
    ("http://hl7.org/fhir/sid/us-ssn", "2.16.840.1.113883.4.1"),
    (
        "http://hl7.org/fhir/sid/us-medicare",
        "2.16.840.1.113883.4.572",
    ),
    ("http://hl7.org/fhir/sid/us-mbi", "2.16.840.1.113883.4.927"),
];

const US_NPI: &str = "http://hl7.org/fhir/sid/us-npi";

static SITE: SiteNames = SiteNames::new();

/// Give an assigning authority of your site (`HOSP`) its address.
///
/// Both directions use it from then on, in the whole process: identifiers of
/// `HOSP` get this `system`.
///
/// ```
/// use vyna_hl7_fhir::converters::identifiers::register_assigning_authority;
///
/// register_assigning_authority("DOCHOSP", "https://hospital.test/mrn").unwrap();
/// ```
///
/// # Errors
///
/// When the name is empty, or the address is not one (`http:`, `https:` or
/// `urn:`).
pub fn register_assigning_authority(name: &str, address: &str) -> ConversionResult<()> {
    SITE.register(name, address)
}

/// `system` and `assigner` for an HD: name, universal ID and its type.
fn authority(name: &str, id: &str, id_type: &str) -> (Option<String>, Option<Box<Reference>>) {
    let organization = |display: &str| {
        (!display.is_empty()).then(|| {
            Box::new(Reference {
                reference: None,
                type_: Some("Organization".to_string()),
                identifier: None,
                display: Some(display.to_string()),
            })
        })
    };
    let of_oid = |oid: &str| {
        let known = REGISTRY.iter().find(|(_, known)| *known == oid);
        known.map_or_else(
            || format!("urn:oid:{oid}"),
            |(address, _)| (*address).to_string(),
        )
    };
    let address = |value: &str| {
        let oid = value.strip_prefix("urn:oid:").unwrap_or(value);
        if is_oid(oid) {
            Some(of_oid(oid))
        } else if is_uuid(value) {
            Some(format!("urn:uuid:{}", value.to_ascii_lowercase()))
        } else {
            is_address(value).then(|| value.to_string())
        }
    };
    if let Some(system) = SITE.address(name) {
        return (Some(system), None);
    }
    // The type tells what the ID is; a wrong one makes no address of it.
    let universal = match id_type {
        "ISO" => address(id).filter(|_| is_oid(id.strip_prefix("urn:oid:").unwrap_or(id))),
        _ => address(id),
    };
    if name == "NPI" {
        return (Some(US_NPI.to_string()), None);
    }
    if universal.is_some() {
        return (universal, organization(name));
    }
    // Many senders put the OID or the address where the name belongs.
    match address(name) {
        Some(system) => (Some(system), organization(id)),
        None => (None, organization(if name.is_empty() { id } else { name })),
    }
}

/// An identifier type of table 0203.
pub(crate) fn identifier_type(code: &str) -> CodeableConcept {
    CodeableConcept {
        coding: Some(vec![Coding {
            system: Some("http://terminology.hl7.org/CodeSystem/v2-0203".to_string()),
            version: None,
            code: Some(code.to_string()),
            display: None,
        }]),
        text: None,
    }
}

/// The identifier with its value and HD at these paths; `None` without a
/// value.
fn read(terser: &Terser, value: &str, hd: [String; 3]) -> Option<Identifier> {
    let get = |path: &str| terser.get(path).ok().flatten().unwrap_or_default();
    let value = get(value);
    let (system, assigner) = authority(get(&hd[0]), get(&hd[1]), get(&hd[2]));
    (!value.is_empty()).then(|| Identifier {
        use_: None,
        type_: None,
        system,
        value: Some(value.to_string()),
        assigner,
    })
}

/// `system` and `assigner` from the HD in a component (CX-4, XCN-9).
pub(crate) fn authority_at(
    terser: &Terser,
    path: &str,
) -> (Option<String>, Option<Box<Reference>>) {
    let get = |number: u8| {
        let value = terser.get(&format!("{path}-{number}")).ok().flatten();
        value.unwrap_or_default()
    };
    authority(get(1), get(2), get(3))
}

/// A CX field: ID, check digit, scheme, assigning authority, type.
pub(crate) fn from_cx(terser: &Terser, path: &str) -> Option<Identifier> {
    let hd = [1, 2, 3].map(|part| format!("{path}-4-{part}"));
    read(terser, &format!("{path}-1"), hd)
}

/// An EI field (placer order number, ...): ID, name, universal ID, type.
pub(crate) fn from_ei(terser: &Terser, path: &str, code: &str) -> Option<Identifier> {
    let hd = [2, 3, 4].map(|part| format!("{path}-{part}"));
    let mut identifier = read(terser, &format!("{path}-1"), hd)?;
    identifier.type_ = Some(identifier_type(code));
    Some(identifier)
}

/// One EI of an EIP field (specimen ID): 1 is of the placer, 2 of the filler.
pub(crate) fn from_eip(
    terser: &Terser,
    path: &str,
    component: u8,
    code: &str,
) -> Option<Identifier> {
    from_ei(terser, &format!("{path}-{component}"), code)
}

/// Name, universal ID and its type for the HD of an identifier.
pub(crate) fn to_hd(identifier: &Identifier) -> [String; 3] {
    let assigner = identifier.assigner.as_deref();
    let name = assigner
        .and_then(|assigner| assigner.display.clone())
        .unwrap_or_default();
    let universal = |id: &str, id_type: &str| [name.clone(), id.to_string(), id_type.to_string()];
    let Some(system) = identifier.system.as_deref().filter(|s| !s.is_empty()) else {
        return [name, String::new(), String::new()];
    };
    if let Some(site) = SITE.name(system) {
        return [site, String::new(), String::new()];
    }
    if let Some((_, oid)) = REGISTRY.iter().find(|(address, _)| *address == system) {
        return universal(oid, "ISO");
    }
    if let Some(oid) = system.strip_prefix("urn:oid:") {
        if is_oid(oid) {
            return universal(oid, "ISO");
        }
        // Before 0.13 a name became `urn:oid:<name>`.
        return [oid.to_string(), String::new(), String::new()];
    }
    match system.strip_prefix("urn:uuid:") {
        Some(uuid) => universal(uuid, "UUID"),
        None => universal(system, "URI"),
    }
}

/// Write the HD of an identifier to a component (0-based, as in
/// [`Segment::set_component`]).
pub(crate) fn set_hd(
    segment: &mut Segment,
    field: usize,
    repetition: usize,
    component: usize,
    identifier: &Identifier,
) {
    let [name, id, id_type] = to_hd(identifier);
    if name.is_empty() && id.is_empty() {
        return;
    }
    if segment
        .set_component(field, repetition, component, name)
        .is_err()
        || id.is_empty()
    {
        return;
    }
    let written = segment
        .fields
        .get_mut(field - 1)
        .and_then(|field| field.repetitions.get_mut(repetition))
        .and_then(|repetition| repetition.components.get_mut(component));
    if let Some(written) = written {
        if written.subcomponents.is_empty() {
            written.add_subcomponent(SubComponent::new(""));
        }
        written.add_subcomponent(SubComponent::new(id));
        written.add_subcomponent(SubComponent::new(id_type));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyna_hl7_core::Delimiters;
    use vyna_hl7_parser::parse_message;

    fn read_cx(cx: &str) -> Identifier {
        let message = parse_message(&format!(
            "MSH|^~\\&|A|B|C|D|2024||ADT^A01|1|P|2.5\rPID|1||{cx}"
        ))
        .unwrap();
        from_cx(&Terser::new(&message), "PID-3").unwrap()
    }

    fn name_of(identifier: &Identifier) -> Option<&str> {
        identifier.assigner.as_ref()?.display.as_deref()
    }

    #[test]
    fn only_a_universal_id_is_a_system() {
        for (cx, system, name) in [
            ("7^^^HOSP", None, Some("HOSP")),
            ("7", None, None),
            (
                "7^^^HOSP&1.2.840.99.1&ISO",
                Some("urn:oid:1.2.840.99.1"),
                Some("HOSP"),
            ),
            ("7^^^&1.2.840.99.1&ISO", Some("urn:oid:1.2.840.99.1"), None),
            ("7^^^1.2.840.99.1", Some("urn:oid:1.2.840.99.1"), None),
            (
                "7^^^LAB&0F8FAD5B-D9CB-469F-A165-70867728950E&UUID",
                Some("urn:uuid:0f8fad5b-d9cb-469f-a165-70867728950e"),
                Some("LAB"),
            ),
            (
                "7^^^LAB&https://lab.test/id&URI",
                Some("https://lab.test/id"),
                Some("LAB"),
            ),
            // Not an OID, so no address, whatever the type says.
            ("7^^^LAB&HOSP&ISO", None, Some("LAB")),
            ("7^^^&lab.test&DNS", None, Some("lab.test")),
            ("7^^^NPI", Some(US_NPI), None),
            ("7^^^&2.16.840.1.113883.4.6&ISO", Some(US_NPI), None),
        ] {
            let identifier = read_cx(cx);
            assert_eq!(identifier.system.as_deref(), system, "{cx}");
            assert_eq!(name_of(&identifier), name, "{cx}");
        }
    }

    #[test]
    fn an_authority_comes_back_as_it_was() {
        let round_trip = |identifier: &Identifier| {
            let mut pid = Segment::new("PID");
            pid.set_component(3, 0, 0, "7").unwrap();
            set_hd(&mut pid, 3, 0, 3, identifier);
            pid.encode(&Delimiters::default())
        };
        for hd in [
            "HOSP",
            "HOSP&1.2.840.99.1&ISO",
            "&1.2.840.99.1&ISO",
            "LAB&0f8fad5b-d9cb-469f-a165-70867728950e&UUID",
            "&https://lab.test/id&URI",
        ] {
            let identifier = read_cx(&format!("7^^^{hd}"));
            assert_eq!(round_trip(&identifier), format!("PID|||7^^^{hd}"));
        }
        // As earlier releases wrote it.
        let mut old = read_cx("7");
        old.system = Some("urn:oid:HOSP".to_string());
        assert_eq!(round_trip(&old), "PID|||7^^^HOSP");
    }

    #[test]
    fn a_site_can_name_its_authorities() {
        register_assigning_authority("UNITHOSP", "https://site.test/mrn").unwrap();
        let identifier = read_cx("7^^^UNITHOSP");
        assert_eq!(identifier.system.as_deref(), Some("https://site.test/mrn"));
        assert_eq!(to_hd(&identifier)[0], "UNITHOSP");
        assert!(register_assigning_authority("X", "HOSP").is_err());
    }
}
