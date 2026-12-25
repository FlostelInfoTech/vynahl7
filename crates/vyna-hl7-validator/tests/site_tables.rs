//! Site-local code tables: strict validation stays strict while feeds that
//! extend the standard tables register their codes explicitly.

use vyna_hl7_core::Version;
use vyna_hl7_core::builders::pharmacy::RdeO11Builder;
use vyna_hl7_validator::Validator;

fn order_of(give_code: &str) -> vyna_hl7_core::Message {
    RdeO11Builder::new(Version::V2_5)
        .sending_application("SEND")
        .sending_facility("SFAC")
        .receiving_application("RECV")
        .receiving_facility("RFAC")
        .patient_id("12345")
        .patient_name("Smith", "John")
        .placer_order_number("RX1")
        .order_control("NW")
        .give_code(give_code)
        .give_amount_minimum("1")
        .give_units("TAB^Tablet^L")
        .route("PO")
        .build()
        .unwrap()
}

fn errors(give_code: &str) -> Vec<String> {
    let validator = Validator::for_message_type(Version::V2_5, "RDE", "O11").unwrap();
    let result = validator.validate(&order_of(give_code));
    result.errors.iter().map(|e| e.message.clone()).collect()
}

#[test]
fn table_0292_is_for_vaccines_only() {
    // The code names its system, and that is not the one of vaccines
    for drug in ["00093-0058^Lorazepam^NDC", "197900^Lorazepam^RXNORM"] {
        assert_eq!(errors(drug), Vec::<String>::new());
    }
    assert_eq!(errors("08^HepB^CVX"), Vec::<String>::new());
    for no_vaccine in ["00093-0058^Lorazepam", "00093-0058^Lorazepam^CVX"] {
        assert!(errors(no_vaccine).iter().any(|e| e.contains("0292")));
    }
}

#[test]
fn site_extension_accepts_site_values_and_keeps_standard_ones() {
    let message = order_of("00093-0058^Lorazepam");
    let mut validator = Validator::for_message_type(Version::V2_5, "RDE", "O11").unwrap();
    validator
        .table_registry_mut()
        .get_table_mut("0292")
        .unwrap()
        .add_value("00093-0058", "Lorazepam 1mg tablet (site NDC)", false);

    let result = validator.validate(&message);
    assert!(
        result.errors.is_empty(),
        "extended table should accept the NDC code, got: {:?}",
        result.errors
    );

    // The standard CVX set is untouched by the extension.
    let registry = validator.table_registry();
    assert!(registry.validate("0292", "08").is_valid());
    assert!(registry.validate("0292", "00093-0058").is_valid());
    assert!(!registry.validate("0292", "NOT-A-CODE").is_valid());
}

#[test]
fn tables_without_values_accept_the_codes_of_the_real_world() {
    // HL7 gives no values for these, so any is right
    let registry = vyna_hl7_validator::TableRegistry::new();
    for (table, code) in [
        ("0088", "93458"),
        ("0333", "MA"),
        ("0340", "25"),
        ("0347", "CA"),
        ("0456", "0450"),
    ] {
        assert!(registry.get_table(table).is_none(), "{table} {code}");
    }
}

fn admission(hospital_service: &str, event: &str) -> vyna_hl7_core::Message {
    let text = format!(
        "MSH|^~\\&|A|B|C|D|20240115120000||ADT^A01^ADT_A01|1|P|2.5\r\
         EVN|{event}|20240115120000\r\
         PID|1||123^^^HOSP^MR||Doe^Jane||19800101|F\r\
         PV1|1|I||||||||{hospital_service}\r"
    );
    vyna_hl7_parser::parse_message(&text).unwrap()
}

#[test]
fn a_user_defined_table_suggests_and_a_table_of_hl7_binds() {
    let mut validator = Validator::for_message_type(Version::V2_5, "ADT", "A01").unwrap();

    // Hospital service, table 0069: a site has more than the five of HL7
    let result = validator.validate(&admission("ICU", "A01"));
    assert!(result.errors.is_empty(), "{:?}", result.errors);
    let warned = |w: &vyna_hl7_validator::ValidationWarning| w.location == "PV1[3]-10";
    assert_eq!(
        result.warnings.iter().filter(|w| warned(w)).count(),
        1,
        "{:?}",
        result.warnings
    );
    assert!(
        validator
            .validate(&admission("MED", "A01"))
            .warnings
            .is_empty()
    );

    // Event type, table 0003, is HL7's own
    assert!(!validator.validate(&admission("MED", "A1X")).is_valid());

    // A site that lists its services can enforce the list
    let table = validator
        .table_registry_mut()
        .get_table_mut("0069")
        .unwrap();
    table.add_value("ICU", "Intensive care", false);
    table.user_defined = false;
    assert!(validator.validate(&admission("ICU", "A01")).is_valid());
    assert!(!validator.validate(&admission("IUC", "A01")).is_valid());
}
