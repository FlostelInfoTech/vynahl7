//! Coding systems: HL7 v2 names (table 0396) and their FHIR addresses.
//!
//! A coded field (OBX-3, DG1-3, RXA-5, ...) names its coding system in
//! component 3. FHIR wants the address of that system instead, and nothing
//! else: a name that has no address leaves `Coding.system` out.
//!
//! The addresses are those of HL7 (<https://terminology.hl7.org>). A site can
//! give its own coding systems an address with [`register_coding_system`].

use super::site::SiteNames;
use crate::error::ConversionResult;
use vyna_hl7_terser::Terser;

/// Name in table 0396, address, OID. When several names share an address,
/// the first is the one written to HL7. `LNC`, `ICD10`, `ICD9` and `CPT` are
/// not in the table, but in use: they are read, never written.
const SYSTEMS: &[(&str, &str, &str)] = &[
    ("LN", "http://loinc.org", "2.16.840.1.113883.6.1"),
    ("LNC", "http://loinc.org", ""),
    ("SCT", "http://snomed.info/sct", "2.16.840.1.113883.6.96"),
    (
        "SNM",
        "http://terminology.hl7.org/CodeSystem/snm",
        "2.16.840.1.113883.6.5",
    ),
    (
        "SNM3",
        "http://terminology.hl7.org/CodeSystem/SNM3",
        "2.16.840.1.113883.6.51",
    ),
    (
        "SNT",
        "http://terminology.hl7.org/CodeSystem/SNT",
        "2.16.840.1.113883.6.52",
    ),
    (
        "SDM",
        "http://terminology.hl7.org/CodeSystem/SDM",
        "2.16.840.1.113883.6.53",
    ),
    (
        "I10",
        "http://hl7.org/fhir/sid/icd-10",
        "2.16.840.1.113883.6.3",
    ),
    ("ICD10", "http://hl7.org/fhir/sid/icd-10", ""),
    (
        "I10C",
        "http://hl7.org/fhir/sid/icd-10-cm",
        "2.16.840.1.113883.6.90",
    ),
    (
        "I10P",
        "http://www.cms.gov/Medicare/Coding/ICD10",
        "2.16.840.1.113883.6.4",
    ),
    (
        "ICD10CA",
        "http://hl7.org/fhir/sid/icd-10-ca",
        "2.16.840.1.113883.6.94",
    ),
    (
        "I9",
        "http://terminology.hl7.org/CodeSystem/icd9",
        "2.16.840.1.113883.6.42",
    ),
    ("ICD9", "http://terminology.hl7.org/CodeSystem/icd9", ""),
    (
        "I9C",
        "http://hl7.org/fhir/sid/icd-9-cm",
        "2.16.840.1.113883.6.103",
    ),
    (
        "I9CDX",
        "http://hl7.org/fhir/sid/icd-9-cm",
        "2.16.840.1.113883.6.103",
    ),
    (
        "I9CP",
        "http://hl7.org/fhir/sid/icd-9-cm",
        "2.16.840.1.113883.6.104",
    ),
    (
        "ICDO",
        "http://terminology.hl7.org/CodeSystem/icd-o",
        "2.16.840.1.113883.6.43",
    ),
    (
        "ICDO3",
        "http://terminology.hl7.org/CodeSystem/icd-o-3",
        "2.16.840.1.113883.6.43.1",
    ),
    (
        "ICF",
        "http://hl7.org/fhir/sid/icf",
        "2.16.840.1.113883.6.254",
    ),
    (
        "ICSD",
        "http://terminology.hl7.org/CodeSystem/ICSD",
        "2.16.840.1.113883.6.45",
    ),
    (
        "C4",
        "http://www.ama-assn.org/go/cpt",
        "2.16.840.1.113883.6.12",
    ),
    ("CPT", "http://www.ama-assn.org/go/cpt", ""),
    (
        "C5",
        "http://terminology.hl7.org/CodeSystem/C5",
        "2.16.840.1.113883.6.82",
    ),
    (
        "CD2",
        "http://terminology.hl7.org/CodeSystem/CD2",
        "2.16.840.1.113883.6.13",
    ),
    (
        "HCPCS",
        "http://www.cms.gov/Medicare/Coding/HCPCSReleaseCodeSets",
        "2.16.840.1.113883.6.285",
    ),
    (
        "CVX",
        "http://hl7.org/fhir/sid/cvx",
        "2.16.840.1.113883.12.292",
    ),
    (
        "MVX",
        "http://hl7.org/fhir/sid/mvx",
        "2.16.840.1.113883.12.227",
    ),
    (
        "NDC",
        "http://hl7.org/fhir/sid/ndc",
        "2.16.840.1.113883.6.69",
    ),
    (
        "RXNORM",
        "http://www.nlm.nih.gov/research/umls/rxnorm",
        "2.16.840.1.113883.6.88",
    ),
    (
        "NDFRT",
        "http://hl7.org/fhir/ndfrt",
        "2.16.840.1.113883.6.209",
    ),
    (
        "FDAUNII",
        "http://fdasis.nlm.nih.gov",
        "2.16.840.1.113883.4.9",
    ),
    (
        "FDDC",
        "http://terminology.hl7.org/CodeSystem/FDDC",
        "2.16.840.1.113883.6.64",
    ),
    ("WC", "http://www.whocc.no/atc", "2.16.840.1.113883.6.73"),
    (
        "CAS",
        "http://terminology.hl7.org/CodeSystem/CAS",
        "2.16.840.1.113883.6.61",
    ),
    ("UCUM", "http://unitsofmeasure.org", "2.16.840.1.113883.6.8"),
    (
        "MDC",
        "urn:iso:std:iso:11073:10101",
        "2.16.840.1.113883.6.24",
    ),
    (
        "DCM",
        "http://dicom.nema.org/resources/ontology/DCM",
        "1.2.840.10008.2.16.4",
    ),
    (
        "DCL",
        "http://terminology.hl7.org/CodeSystem/DCL",
        "2.16.840.1.113883.6.83",
    ),
    (
        "ACR",
        "http://terminology.hl7.org/CodeSystem/ACR",
        "2.16.840.1.113883.6.76",
    ),
    (
        "NCIT",
        "http://ncicb.nci.nih.gov/xml/owl/EVS/Thesaurus.owl",
        "2.16.840.1.113883.3.26.1.1",
    ),
    (
        "UML",
        "http://terminology.hl7.org/CodeSystem/umls",
        "2.16.840.1.113883.6.86",
    ),
    (
        "CLINVAR-V",
        "http://www.ncbi.nlm.nih.gov/clinvar",
        "2.16.840.1.113883.6.319",
    ),
    ("CAPECC", "http://cap.org/eCC", ""),
    (
        "CDCREC",
        "urn:oid:2.16.840.1.113883.6.238",
        "2.16.840.1.113883.6.238",
    ),
    (
        "HSLOC",
        "https://www.cdc.gov/nhsn/cdaportal/terminology/codesystem/hsloc.html",
        "2.16.840.1.113883.6.259",
    ),
    (
        "NPI",
        "http://hl7.org/fhir/sid/us-npi",
        "2.16.840.1.113883.4.6",
    ),
    (
        "NAICS",
        "http://terminology.hl7.org/CodeSystem/naics",
        "2.16.840.1.113883.6.85",
    ),
    (
        "SOC",
        "http://terminology.hl7.org/CodeSystem/soc",
        "2.16.840.1.113883.6.243",
    ),
    ("USPS", "https://www.usps.com/", "2.16.840.1.113883.6.350"),
    (
        "FIPS5_2",
        "http://terminology.hl7.org/CodeSystem/FIPS52",
        "2.16.840.1.113883.6.92",
    ),
    (
        "FIPS6_4",
        "http://terminology.hl7.org/CodeSystem/FIPS64",
        "2.16.840.1.113883.6.93",
    ),
    ("ISO3166_1", "urn:iso:std:iso:3166", "1.0.3166.1"),
    ("ISO3166_2", "urn:iso:std:iso:3166:-2", "1.0.3166.2"),
    (
        "ISO4217",
        "http://terminology.hl7.org/CodeSystem/iso4217",
        "1.0.4217",
    ),
    (
        "ACTCODE",
        "http://terminology.hl7.org/CodeSystem/v3-ActCode",
        "2.16.840.1.113883.5.4",
    ),
    (
        "NULLFL",
        "http://terminology.hl7.org/CodeSystem/v3-NullFlavor",
        "2.16.840.1.113883.5.1008",
    ),
    (
        "DAR",
        "http://terminology.hl7.org/CodeSystem/data-absent-reason",
        "2.16.840.1.113883.4.642.4.1048",
    ),
    (
        "ROLECODE",
        "http://terminology.hl7.org/CodeSystem/v3-RoleCode",
        "2.16.840.1.113883.5.111",
    ),
    (
        "ROLECLASS",
        "http://terminology.hl7.org/CodeSystem/v3-RoleClass",
        "2.16.840.1.113883.5.110",
    ),
    (
        "ENTITYCODE",
        "http://terminology.hl7.org/CodeSystem/v3-EntityCode",
        "2.16.840.1.113883.5.1060",
    ),
    (
        "ENTITYHDLG",
        "http://terminology.hl7.org/CodeSystem/v3-EntityHandling",
        "2.16.840.1.113883.5.42",
    ),
    (
        "EDLEVEL",
        "http://terminology.hl7.org/CodeSystem/v3-EducationLevel",
        "2.16.840.1.113883.5.1077",
    ),
    (
        "OBSMETHOD",
        "http://terminology.hl7.org/CodeSystem/v3-ObservationMethod",
        "2.16.840.1.113883.5.84",
    ),
];

/// Addresses that are not the registered one, as earlier releases or other
/// systems wrote them.
const OTHER_ADDRESSES: &[(&str, &str)] = &[("http://hl7.org/fhir/sid/icd-10-pcs", "I10P")];

/// The HL7 v2 tables that HL7 publishes as a code system.
const V2_TABLES: &[u16] = &[
    1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 17, 27, 33, 34, 38, 48, 52, 61, 62, 63, 65, 66, 69, 70, 74, 76,
    80, 83, 85, 91, 92, 98, 100, 102, 103, 104, 105, 106, 107, 108, 109, 116, 119, 121, 122, 123,
    124, 126, 127, 128, 130, 131, 133, 135, 137, 140, 142, 144, 145, 146, 147, 148, 149, 150, 155,
    156, 157, 158, 159, 160, 161, 162, 163, 164, 165, 166, 167, 168, 169, 170, 173, 174, 175, 177,
    178, 179, 180, 181, 183, 185, 187, 189, 190, 191, 193, 200, 201, 202, 203, 204, 205, 206, 207,
    208, 209, 210, 211, 213, 214, 215, 216, 217, 220, 223, 224, 225, 228, 230, 231, 232, 234, 235,
    236, 237, 238, 239, 240, 241, 242, 243, 247, 248, 250, 251, 252, 253, 254, 255, 256, 257, 258,
    260, 261, 262, 263, 265, 267, 268, 269, 270, 271, 272, 273, 275, 276, 277, 278, 279, 280, 281,
    282, 283, 284, 286, 287, 290, 291, 294, 298, 299, 301, 305, 309, 311, 315, 316, 317, 321, 322,
    323, 324, 325, 326, 329, 330, 331, 332, 334, 335, 336, 337, 339, 344, 353, 354, 355, 356, 357,
    359, 360, 364, 365, 366, 367, 368, 369, 370, 371, 372, 373, 374, 375, 376, 377, 383, 384, 387,
    388, 389, 391, 392, 393, 394, 395, 396, 397, 398, 401, 402, 403, 404, 406, 409, 415, 416, 417,
    418, 421, 422, 423, 424, 425, 426, 427, 428, 429, 430, 431, 432, 433, 434, 435, 436, 437, 438,
    440, 441, 442, 443, 444, 445, 450, 457, 465, 466, 468, 469, 470, 472, 473, 474, 475, 477, 478,
    480, 482, 483, 484, 485, 487, 488, 489, 490, 491, 492, 493, 494, 495, 496, 497, 498, 499, 500,
    501, 502, 503, 504, 505, 506, 507, 508, 510, 511, 513, 514, 516, 517, 518, 520, 523, 524, 527,
    528, 529, 530, 532, 534, 535, 536, 538, 540, 544, 547, 548, 550, 553, 554, 555, 556, 557, 558,
    559, 560, 561, 562, 564, 565, 566, 569, 570, 571, 572, 615, 616, 617, 618, 625, 634, 642, 651,
    653, 657, 659, 667, 669, 682, 702, 717, 728, 731, 734, 739, 742, 749, 755, 757, 759, 761, 763,
    776, 778, 790, 793, 806, 818, 834, 868, 871, 881, 882, 894, 904, 905, 906, 907, 909, 912, 914,
    916, 917, 918, 919, 920, 921, 922, 923, 924, 925, 926, 927, 933, 935, 936, 937, 938, 939, 940,
    942, 945, 946, 948, 949, 950, 951, 970, 971, 4000,
];

const V2_TABLE_ADDRESS: &str = "http://terminology.hl7.org/CodeSystem/v2-";

static SITE: SiteNames = SiteNames::new();

/// Give a coding system of your site (`L`, `99LAB`, ...) its address.
///
/// Both directions use it from then on, in the whole process. It also wins
/// over the built-in address of a name.
///
/// ```
/// use vyna_hl7_fhir::converters::coding_systems::{
///     convert_coding_system, register_coding_system,
/// };
///
/// register_coding_system("99DOCLAB", "https://lab.test/codes").unwrap();
/// assert_eq!(
///     convert_coding_system("99DOCLAB").as_deref(),
///     Some("https://lab.test/codes")
/// );
/// ```
///
/// # Errors
///
/// When the name is empty, or the address is not one (`http:`, `https:` or
/// `urn:`).
pub fn register_coding_system(name: &str, address: &str) -> ConversionResult<()> {
    SITE.register(name, address)
}

/// The FHIR address of an HL7 v2 coding system.
///
/// Takes a name of table 0396, an HL7 table (`HL70203`), an OID or an
/// address. `None` when there is no address for it.
pub fn convert_coding_system(system: &str) -> Option<String> {
    if let Some(address) = SITE.address(system) {
        return Some(address);
    }
    if let Some((_, address, _)) = SYSTEMS.iter().find(|(name, ..)| *name == system) {
        return Some((*address).to_string());
    }
    if let Some(table) = system.strip_prefix("HL7")
        && table.len() == 4
        && let Ok(number) = table.parse::<u16>()
        && V2_TABLES.binary_search(&number).is_ok()
    {
        return Some(format!("{V2_TABLE_ADDRESS}{table}"));
    }
    let oid = system.strip_prefix("urn:oid:").unwrap_or(system);
    if is_oid(oid) {
        let known = SYSTEMS.iter().find(|(.., known)| *known == oid);
        return Some(known.map_or_else(
            || format!("urn:oid:{oid}"),
            |(_, address, _)| (*address).to_string(),
        ));
    }
    is_address(system).then(|| system.to_string())
}

/// The name of a FHIR coding system in HL7 v2 (component 3).
///
/// `L`, the code of HL7 for a local system, when it has no name.
pub fn coding_system_name(address: &str) -> String {
    if let Some(name) = SITE.name(address) {
        return name;
    }
    let oid = address.strip_prefix("urn:oid:").unwrap_or_default();
    let known = SYSTEMS
        .iter()
        .find(|(_, known, known_oid)| *known == address || (!oid.is_empty() && *known_oid == oid))
        .map(|(name, ..)| *name)
        .or_else(|| {
            let other = OTHER_ADDRESSES.iter().find(|(other, _)| *other == address);
            other.map(|(_, name)| *name)
        });
    if let Some(name) = known {
        return name.to_string();
    }
    if let Some(table) = address.strip_prefix(V2_TABLE_ADDRESS)
        && table.len() == 4
        && table.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("HL7{table}");
    }
    // Before 0.13 a name without an address became `urn:oid:<name>`.
    if !oid.is_empty() && !is_oid(oid) {
        return oid.to_string();
    }
    "L".to_string()
}

/// The coding system of the coded field at `path`: component 3, or the OID
/// in component 14 (HL7 v2.7 on) when component 3 has no address.
pub(crate) fn system_of(terser: &Terser, path: &str) -> Option<String> {
    let component = |number: u8| {
        let value = terser.get(&format!("{path}-{number}")).ok().flatten();
        value.filter(|value| !value.is_empty())
    };
    component(3).and_then(convert_coding_system).or_else(|| {
        component(14)
            .filter(|oid| is_oid(oid))
            .and_then(convert_coding_system)
    })
}

/// Like [`system_of`], for a field that HL7 binds to a table: without a
/// component 3 the code is one of that table.
pub(crate) fn system_or_table(terser: &Terser, path: &str, table: &str) -> Option<String> {
    let named = terser.get(&format!("{path}-3")).ok().flatten();
    if named.is_none_or(str::is_empty) {
        return system_of(terser, path).or_else(|| convert_coding_system(table));
    }
    system_of(terser, path)
}

/// An OID: numbers with dots, without leading zeros, at least three.
pub(crate) fn is_oid(value: &str) -> bool {
    let mut arcs = value.split('.');
    matches!(arcs.next(), Some("0" | "1" | "2"))
        && value.split('.').count() >= 3
        && arcs.all(|arc| {
            !arc.is_empty()
                && arc.bytes().all(|b| b.is_ascii_digit())
                && (arc == "0" || !arc.starts_with('0'))
        })
}

pub(crate) fn is_uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// An address FHIR accepts as a `system`.
pub(crate) fn is_address(value: &str) -> bool {
    if value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some(oid) = value.strip_prefix("urn:oid:") {
        return is_oid(oid);
    }
    if let Some(uuid) = value.strip_prefix("urn:uuid:") {
        return is_uuid(uuid);
    }
    ["http://", "https://", "urn:"].iter().any(|scheme| {
        value
            .strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use vyna_hl7_parser::parse_message;

    #[test]
    fn names_become_the_addresses_of_hl7() {
        for (name, address) in [
            ("CVX", "http://hl7.org/fhir/sid/cvx"),
            ("NDC", "http://hl7.org/fhir/sid/ndc"),
            ("LN", "http://loinc.org"),
            ("LNC", "http://loinc.org"),
            ("SCT", "http://snomed.info/sct"),
            // SNOMED of 1984 is not SNOMED CT.
            ("SNM", "http://terminology.hl7.org/CodeSystem/snm"),
            ("I10", "http://hl7.org/fhir/sid/icd-10"),
            ("I10C", "http://hl7.org/fhir/sid/icd-10-cm"),
            ("I10P", "http://www.cms.gov/Medicare/Coding/ICD10"),
            // The ICD-9 of the WHO, and the one of the United States.
            ("I9", "http://terminology.hl7.org/CodeSystem/icd9"),
            ("I9C", "http://hl7.org/fhir/sid/icd-9-cm"),
            ("C4", "http://www.ama-assn.org/go/cpt"),
            ("HL70203", "http://terminology.hl7.org/CodeSystem/v2-0203"),
            ("2.16.840.1.113883.6.1", "http://loinc.org"),
            ("1.2.840.99.7", "urn:oid:1.2.840.99.7"),
            ("https://lab.test/codes", "https://lab.test/codes"),
        ] {
            assert_eq!(
                convert_coding_system(name).as_deref(),
                Some(address),
                "{name}"
            );
        }
    }

    #[test]
    fn a_name_without_an_address_gives_none() {
        // HL70112: HL7 has no code system for that table.
        for name in [
            "",
            "L",
            "99LAB",
            "LOCAL",
            "HL70112",
            "HL7",
            "1.2",
            "urn:oid:HOSP",
            "a b",
        ] {
            assert_eq!(convert_coding_system(name), None, "{name}");
        }
    }

    #[test]
    fn every_name_comes_back() {
        for (_, address, _) in SYSTEMS {
            assert!(is_address(address), "{address}");
            let name = coding_system_name(address);
            assert_eq!(convert_coding_system(&name).as_deref(), Some(*address));
        }
        assert!(V2_TABLES.is_sorted());
        for (address, name) in [
            ("http://hl7.org/fhir/sid/icd-9-cm", "I9C"),
            ("http://hl7.org/fhir/sid/icd-10", "I10"),
            ("http://hl7.org/fhir/sid/icd-10-pcs", "I10P"),
            ("http://www.ama-assn.org/go/cpt", "C4"),
            ("http://terminology.hl7.org/CodeSystem/v2-0078", "HL70078"),
            ("urn:oid:2.16.840.1.113883.6.96", "SCT"),
            ("urn:oid:LOCAL", "LOCAL"),
            ("https://unknown.test/codes", "L"),
            // The German ICD-10 is not the ICD-10 of the WHO.
            ("http://fhir.de/CodeSystem/bfarm/icd-10-gm", "L"),
        ] {
            assert_eq!(coding_system_name(address), name, "{address}");
        }
    }

    #[test]
    fn a_site_can_name_its_systems() {
        register_coding_system("99UNITTEST", "https://site.test/codes").unwrap();
        assert_eq!(
            convert_coding_system("99UNITTEST").as_deref(),
            Some("https://site.test/codes")
        );
        assert_eq!(coding_system_name("https://site.test/codes"), "99UNITTEST");
        assert!(register_coding_system("99X", "urn:oid:HOSP").is_err());
        assert!(register_coding_system("99X", "lab codes").is_err());
        assert!(register_coding_system("", "https://site.test/x").is_err());
    }

    #[test]
    fn the_oid_and_the_table_of_a_field_are_used() {
        let message = parse_message(
            "MSH|^~\\&|A|B|C|D|2024||ORU^R01|1|P|2.7\r\
             OBX|1|ST|C1^Text^99ACME^^^^^^^^^^^1.2.840.99.8||x\r\
             OBX|2|ST|C1^Text||x\r\
             OBX|3|ST|C1^Text^99ACME||x",
        )
        .unwrap();
        let terser = Terser::new(&message);
        let table = |path| system_or_table(&terser, path, "HL70163");
        assert_eq!(
            system_of(&terser, "OBX-3").as_deref(),
            Some("urn:oid:1.2.840.99.8")
        );
        assert_eq!(system_of(&terser, "OBX(2)-3"), None);
        assert_eq!(
            table("OBX(2)-3").as_deref(),
            Some("http://terminology.hl7.org/CodeSystem/v2-0163")
        );
        // A code of another system is not one of the table.
        assert_eq!(table("OBX(3)-3"), None);
    }
}
