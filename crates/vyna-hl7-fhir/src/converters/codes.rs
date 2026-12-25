//! Codes of HL7 v2 tables and their FHIR counterparts, both ways.
//!
//! The maps are those of HL7's v2-to-FHIR guide
//! (<https://build.fhir.org/ig/HL7/v2-to-fhir/coding_system_maps.html>). A
//! code it does not map has no counterpart: the element is left out, never
//! filled with another meaning.

use super::coding_systems::{convert_coding_system, is_oid, system_of, system_or_table};
use crate::resources::common::{CodeableConcept, Coding, Quantity};
use crate::terser::Terser;

/// Pairs of an HL7 v2 code and a FHIR code. When several v2 codes share a
/// FHIR code, the first is the one written to HL7.
type Map = &'static [(&'static str, &'static str)];

fn to_fhir(map: Map, code: &str) -> Option<&'static str> {
    map.iter()
        .find(|(v2, _)| *v2 == code)
        .map(|(_, fhir)| *fhir)
}

fn to_v2(map: Map, code: &str) -> Option<&'static str> {
    map.iter()
        .find(|(_, fhir)| *fhir == code)
        .map(|(v2, _)| *v2)
}

/// Table 0200 and `HumanName.use`.
const NAME_USE: Map = &[
    ("L", "official"),
    ("R", "official"),
    ("D", "usual"),
    ("M", "maiden"),
    ("N", "nickname"),
    ("TEMP", "temp"),
    ("NAV", "temp"),
    ("BAD", "old"),
    ("MSK", "anonymous"),
];

/// `HumanName.use` for a name type (table 0200).
pub(crate) fn name_use(code: &str) -> Option<String> {
    to_fhir(NAME_USE, code).map(str::to_string)
}

/// The name type (table 0200) for a `HumanName.use`.
pub(crate) fn name_type(use_: &str) -> Option<&'static str> {
    to_v2(NAME_USE, use_)
}

/// Table 0190 and `Address.use`.
const ADDRESS_USE: Map = &[
    ("H", "home"),
    ("O", "work"),
    ("B", "work"),
    ("C", "temp"),
    ("BA", "old"),
    ("BI", "billing"),
];

/// Table 0190 and `Address.type`.
const ADDRESS_TYPE: Map = &[("M", "postal"), ("SH", "postal")];

/// `Address.use` and `Address.type` for an address type (table 0190).
pub(crate) fn address_use_and_type(code: &str) -> (Option<String>, Option<String>) {
    let find = |map| to_fhir(map, code).map(str::to_string);
    (find(ADDRESS_USE), find(ADDRESS_TYPE))
}

/// The address type (table 0190) for `Address.use`, else `Address.type`.
pub(crate) fn address_type(use_: Option<&str>, type_: Option<&str>) -> Option<&'static str> {
    use_.and_then(|use_| to_v2(ADDRESS_USE, use_))
        .or_else(|| type_.and_then(|type_| to_v2(ADDRESS_TYPE, type_)))
}

/// Table 0002 and the code system v3-MaritalStatus. The same letters do not
/// mean the same: `A` is separated in HL7 v2, annulled in v3.
const MARITAL_STATUS: Map = &[
    ("A", "L"),
    ("E", "L"),
    ("D", "D"),
    ("M", "M"),
    ("S", "S"),
    ("W", "W"),
    ("C", "C"),
    ("P", "T"),
    ("G", "T"),
    ("R", "T"),
    ("N", "A"),
    ("I", "I"),
    ("B", "U"),
];

/// The codes of table 0002 that say why there is none, and v3-NullFlavor.
const NO_MARITAL_STATUS: Map = &[("U", "UNK"), ("O", "OTH"), ("T", "NAVU")];

const V3_MARITAL_STATUS: &str = "http://terminology.hl7.org/CodeSystem/v3-MaritalStatus";
const V3_NULL_FLAVOR: &str = "http://terminology.hl7.org/CodeSystem/v3-NullFlavor";
const V2_MARITAL_STATUS: &str = "http://terminology.hl7.org/CodeSystem/v2-0002";

/// Whether a coded field names no coding system, or this HL7 table.
fn of_table(terser: &Terser, path: &str, table: &str) -> bool {
    let named = terser.get(&format!("{path}-3")).ok().flatten();
    named.is_none_or(|named| named.is_empty() || named == table)
}

fn concept(system: Option<String>, code: &str, text: Option<&str>) -> CodeableConcept {
    CodeableConcept {
        coding: Some(vec![Coding {
            system,
            version: None,
            code: Some(code.to_string()),
            display: None,
        }]),
        text: text.map(str::to_string),
    }
}

fn text_at<'t>(terser: &'t Terser, path: &str) -> Option<&'t str> {
    let text = terser.get(&format!("{path}-2")).ok().flatten();
    text.filter(|text| !text.is_empty())
}

/// `Patient.maritalStatus` for the coded field at `path`.
pub(crate) fn marital_status(terser: &Terser, path: &str, code: &str) -> CodeableConcept {
    let text = text_at(terser, path);
    if !of_table(terser, path, "HL70002") {
        return concept(system_of(terser, path), code, text);
    }
    if let Some(status) = to_fhir(MARITAL_STATUS, code) {
        return concept(Some(V3_MARITAL_STATUS.to_string()), status, text);
    }
    match to_fhir(NO_MARITAL_STATUS, code) {
        Some(reason) => concept(Some(V3_NULL_FLAVOR.to_string()), reason, text),
        // A code of the site.
        None => concept(None, code, text),
    }
}

/// The code of table 0002 for a `Patient.maritalStatus`.
pub(crate) fn marital_status_code(coding: &Coding) -> Option<&str> {
    let code = coding.code.as_deref().filter(|code| !code.is_empty())?;
    match coding.system.as_deref() {
        Some(V3_MARITAL_STATUS) => match code {
            // Polygamous: table 0002 has only "Other".
            "P" => Some("O"),
            _ => to_v2(MARITAL_STATUS, code),
        },
        Some(V3_NULL_FLAVOR) => to_v2(NO_MARITAL_STATUS, code).or(Some("U")),
        Some(V2_MARITAL_STATUS) | None => Some(code),
        // Another code system: its codes are not those of the table.
        Some(_) => None,
    }
}

/// The codes of table 0078 in the code system v3-ObservationInterpretation.
const INTERPRETATIONS: &[&str] = &[
    "<", ">", "A", "AA", "AC", "B", "CAR", "D", "DET", "E", "EX", "EXP", "H", "HH", "HM", "HU",
    "I", "IE", "IND", "L", "LL", "LU", "MS", "N", "NCL", "ND", "NEG", "NR", "NS", "OBX", "POS",
    "QCF", "R", "RR", "S", "SDD", "SYN-R", "SYN-S", "TOX", "U", "UNE", "VS", "W", "WR",
];

/// The code system of the interpretation (table 0078) at `path`.
pub(crate) fn interpretation_system(terser: &Terser, path: &str, code: &str) -> Option<String> {
    if !of_table(terser, path, "HL70078") {
        return system_of(terser, path);
    }
    INTERPRETATIONS
        .contains(&code)
        .then(|| "http://terminology.hl7.org/CodeSystem/v3-ObservationInterpretation".to_string())
}

const ACT_CODE: &str = "http://terminology.hl7.org/CodeSystem/v3-ActCode";

/// `Encounter.class` for a patient class (table 0004).
pub(crate) fn patient_class(code: &str) -> Coding {
    let table = || convert_coding_system("HL70004");
    let act_code = || Some(ACT_CODE.to_string());
    let (system, class, display) = match code {
        "I" => (act_code(), "IMP", Some("inpatient encounter")),
        "O" => (act_code(), "AMB", Some("ambulatory")),
        "E" => (act_code(), "EMER", Some("emergency")),
        "P" => (act_code(), "PRENC", Some("pre-admission")),
        "R" => (table(), "R", Some("Recurring patient")),
        "B" => (table(), "B", Some("Obstetrics")),
        "C" => (table(), "C", Some("Commercial Account")),
        "N" => (table(), "N", Some("Not Applicable")),
        "U" => (table(), "U", Some("Unknown")),
        // A code of the site.
        _ => (None, code, None),
    };
    Coding {
        system,
        version: None,
        code: Some(class.to_string()),
        display: display.map(str::to_string),
    }
}

/// `ServiceRequest.priority` for a priority (table 0485, or TQ-6). It has no
/// code for a preoperative, callback or timing critical order.
pub(crate) fn request_priority(code: &str) -> Option<String> {
    to_fhir(&[("S", "stat"), ("A", "asap"), ("R", "routine")], code).map(str::to_string)
}

/// The `CodeableConcept` of a coded field (CE, CWE): its code and its
/// alternate code, one `Coding` each. `None` without a code or a text.
///
/// `table` is the coding system of a code that names none.
pub(crate) fn concept_at(
    terser: &Terser,
    path: &str,
    table: Option<&str>,
) -> Option<CodeableConcept> {
    let part = |number: u8| {
        let value = terser.get(&format!("{path}-{number}")).ok().flatten();
        value.filter(|value| !value.is_empty())
    };
    let coding = |code: &str, system: Option<String>, display: Option<&str>| Coding {
        system,
        version: None,
        code: Some(code.to_string()),
        display: display.map(str::to_string),
    };
    let mut codings = Vec::new();
    if let Some(code) = part(1) {
        let system = match table {
            Some(table) => system_or_table(terser, path, table),
            None => system_of(terser, path),
        };
        codings.push(coding(code, system, part(2)));
    }
    if let Some(code) = part(4) {
        // The OID of the alternate system is in component 17 (v2.7 on).
        let system = part(6).and_then(convert_coding_system).or_else(|| {
            part(17)
                .filter(|oid| is_oid(oid))
                .and_then(convert_coding_system)
        });
        codings.push(coding(code, system, part(5)));
    }
    // Component 9: what the user saw or typed.
    let text = part(9).or_else(|| match part(1) {
        None => part(2).or_else(|| part(5).filter(|_| codings.is_empty())),
        Some(_) => None,
    });
    if codings.is_empty() && text.is_none() {
        return None;
    }
    Some(CodeableConcept {
        coding: (!codings.is_empty()).then_some(codings),
        text: text.map(str::to_string),
    })
}

/// Set the unit of a quantity from its coded field (CE, CWE).
///
/// ⚠️ The code is one of UCUM only when the field says so: HL7's default is
/// ISO+ (v2.5.1 section 7.4.2.6). FHIR allows no `code` without a `system`.
pub(crate) fn set_unit(quantity: &mut Quantity, terser: &Terser, path: &str) {
    let part = |number: u8| {
        let value = terser.get(&format!("{path}-{number}")).ok().flatten();
        value.filter(|value| !value.is_empty())
    };
    quantity.unit = part(2).or_else(|| part(1)).map(str::to_string);
    quantity.system = part(1).and_then(|_| system_of(terser, path));
    quantity.code = part(1)
        .filter(|_| quantity.system.is_some())
        .map(str::to_string);
}

/// A quantity without a unit.
pub(crate) fn number(value: f64) -> Quantity {
    Quantity {
        comparator: None,
        value: Some(value),
        unit: None,
        system: None,
        code: None,
    }
}
