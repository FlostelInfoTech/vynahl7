# vyna-hl7-validator

HL7 v2.x message validation for Rust: structure, data types, code tables and business rules.

## Features

- **Schema validation**: segments, fields and components against the message structures of HL7
- **Data type validation**: formats of dates, times, numbers and so on
- **Vocabulary validation**: codes against the HL7 tables
- **Business rules**: your own rules in Rust, YAML or JSON, with a severity each
- **Versions 2.1 to 2.8**; `list_available_schemas` names the message types of each

## Installation

```toml
[dependencies]
vyna-hl7-validator = "0.13"
```

## Quick Start

```rust
use vyna_hl7_core::Version;
use vyna_hl7_parser::parse_message;
use vyna_hl7_validator::Validator;

let message = parse_message(
    "MSH|^~\\&|APP|FAC|EMR|HOSP|20231010120000||ADT^A01^ADT_A01|MSG001|P|2.5\r\
     EVN|A01|20231010120000\r\
     PID|1||12345^^^HOSP^MR||Doe^John||19800115|M\r\
     PV1|1|I|3N^301^B\r",
)?;

let validator = Validator::for_message_type(Version::V2_5, "ADT", "A01")?;
let result = validator.validate(&message);

for error in &result.errors {
    eprintln!("{}: {}", error.location, error.message);
}
assert!(result.is_valid());
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Severity

Validation is strict: every finding is an error, except for a code outside a
user-defined table (see below). A `ValidationContext` changes that:

```rust
use vyna_hl7_core::Version;
use vyna_hl7_validator::{Severity, ValidationContext, Validator};

// Only structural problems fail, the rest are warnings
let lenient = Validator::for_message_type(Version::V2_5, "ADT", "A01")?
    .with_context(ValidationContext::lenient());

// Strict, but a value that is too long is a warning
let context = ValidationContext::strict().with_invalid_length(Severity::Warning);
let validator = Validator::for_message_type(Version::V2_5, "ADT", "A01")?.with_context(context);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Data Types

```rust
use vyna_hl7_core::types::DataType;
use vyna_hl7_validator::validate_data_type;

assert!(validate_data_type("20231010", DataType::DT).is_valid());
assert!(!validate_data_type("2023-10-10", DataType::DT).is_valid());
assert!(validate_data_type("123.45", DataType::NM).is_valid());
assert!(!validate_data_type("ABC", DataType::NM).is_valid());
```

## Code Tables

```rust
use vyna_hl7_validator::TableRegistry;

let registry = TableRegistry::new();
assert!(registry.validate("0001", "M").is_valid());
assert!(!registry.validate("0001", "X").is_valid());
```

In a message, a code outside a table of HL7 is an error. Outside a
*user-defined* table (such as 0001, sex, or 0069, hospital service) it is a
warning: HL7 only suggests values for those, and a site may add its own. Add
the codes of your site, and enforce the table once it is complete:

```rust
use vyna_hl7_core::Version;
use vyna_hl7_validator::Validator;

let mut validator = Validator::for_message_type(Version::V2_5, "ADT", "A01")?;
let services = validator.table_registry_mut().get_table_mut("0069").unwrap();
services.add_value("ICU", "Intensive care", false);
services.user_defined = false;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`ValidationContext::with_user_table_value(Severity::Error)` enforces all of them.

## Business Rules

```rust
use vyna_hl7_core::Version;
use vyna_hl7_validator::{CrossFieldValidator, RuleSeverity, ValidationRule, Validator};

let mut validator = Validator::for_message_type(Version::V2_5, "ADT", "A01")?;

validator.add_rule(CrossFieldValidator::if_then(
    "inpatient_requires_location",
    "An inpatient has an assigned location",
    RuleSeverity::Error,
    "PV1-2",
    "I",
    "PV1-3",
));
validator.add_rule(CrossFieldValidator::at_least_one(
    "patient_identifier",
    "The patient has an identifier",
    RuleSeverity::Error,
    vec!["PID-3", "PID-4", "PID-18"],
));

// Or any condition: true when the message complies
validator.add_rule(
    ValidationRule::new("one_visit", "At most one PV1", RuleSeverity::Warning)
        .with_condition(|message| message.get_segments_by_id("PV1").len() <= 1),
);
# Ok::<(), Box<dyn std::error::Error>>(())
```

### Rules in YAML or JSON

`RuleConfig::from_yaml_file` and `from_json_file` read them from a file:

```rust
use vyna_hl7_validator::{RuleConfig, RulesEngine};

let config = RuleConfig::from_yaml_str(
    r#"
rules:
  - name: patient_id_required
    description: Patient ID (PID-3) is required
    severity: error
    condition:
      type: field_valued
      field: PID-3
  - name: inpatient_requires_location
    description: An inpatient has an assigned location
    severity: error
    condition:
      type: if_then
      if_field: PV1-2
      if_value: I
      then_field: PV1-3
"#,
)?;

let mut engine = RulesEngine::new();
for rule in config.into_validation_rules()? {
    engine.add_rule(rule);
}
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Related Crates

- **vyna-hl7-parser**: parse HL7 messages before validation
- **vyna-hl7-terser**: access fields in your own rules
- **vyna-hl7-conformance**: validation against conformance profiles

## License

Copyright (c) 2024-2026 Alex SHAO Fan.

Licensed under the MIT License — see the [LICENSE](../../LICENSE) file.
