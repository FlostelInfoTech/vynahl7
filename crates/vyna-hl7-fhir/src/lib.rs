//! HL7 v2.x to FHIR R4 conversion utilities
//!
//! This crate provides functionality to convert HL7 v2.x messages and segments
//! into FHIR R4 resources following the official HL7 v2-to-FHIR mapping specification.
//!
//! # Features
//!
//! - Convert HL7 v2.x segments to FHIR R4 resources
//! - Support for Patient, Observation, Practitioner, and other common resources
//! - Configurable conversion with extension support
//! - Validation of converted resources
//!
//! # Invalid datetime handling
//!
//! Converters are strict about a resource's *primary* timestamp and lenient
//! about *ancillary* ones. An invalid primary timestamp (the instant the
//! clinical event happened, e.g. OBX-14, OBR-7, OBR-22, RXA-3) fails the
//! conversion with [`ConversionError::InvalidFormat`]: the source data is
//! corrupt at its core. An invalid ancillary timestamp is dropped while the
//! resource (and every other field) still converts, preserving the
//! clinically meaningful remainder:
//!
//! - Encounter period bounds (PV1-44, PV1-45)
//! - Specimen collection/received times (SPM-17, SPM-18)
//! - ServiceRequest authored-on and its fallback (ORC-15, ORC-9)
//! - Immunization recorded-at (RXA-22)
//! - Immunization expiration date (RXA-16)
//! - Patient death datetime (PID-29)
//!
//! Absent and empty datetimes behave the same everywhere (field left unset);
//! only present-but-invalid values follow the strict/lenient split above.
//!
//! A time without a zone gets the zone of MSH-7, the default of the message.
//! If MSH-7 has none either, the FHIR value has no zone, which FHIR does not
//! allow: it is not guessed, so add one before you send the resource.
//!
//! # Identifiers
//!
//! `Patient.id` is PID-3-1. FHIR allows letters, digits, `-` and `.`, up to
//! 64 characters. Other characters become `-` and their hexadecimal value,
//! and a longer ID is cut and ends in a hash. References use the same form.
//!
//! `Identifier.system` and `Coding.system` are addresses, so they hold only
//! what is one. An OID, UUID or URL of the message is used as it is, and a
//! coding system of table 0396 gets the address HL7 publishes for it. A name
//! that has no address (`HOSP`, `99LAB`) goes to `assigner.display`, or
//! leaves the coding without a system. If your site has addresses for its
//! names, register them once at the start:
//!
//! ```
//! use vyna_hl7_fhir::converters::{coding_systems, identifiers};
//!
//! identifiers::register_assigning_authority("HOSP", "urn:oid:2.16.840.1.113883.19.5")?;
//! coding_systems::register_coding_system("99LAB", "https://hospital.example/lab-codes")?;
//! # Ok::<(), vyna_hl7_fhir::ConversionError>(())
//! ```
//!
//! # Examples
//!
//! ```rust,ignore
//! use vyna_hl7_fhir::converters::patient::PatientConverter;
//! use vyna_hl7_parser::parse_message;
//!
//! let hl7 = "MSH|^~\\&|SendApp|SendFac|RecApp|RecFac|20240315||ADT^A01|12345|P|2.5\n\
//!            PID|1|12345|67890^^^MRN|DOE^JOHN^A||19800101|M";
//!
//! let message = parse_message(hl7)?;
//! let patient = PatientConverter::convert(&message)?;
//! let json = serde_json::to_string_pretty(&patient)?;
//! ```

pub mod bundle;
pub mod converters;
pub mod error;
pub mod mapping;
pub mod resources;
mod terser;

pub use error::{ConversionError, ConversionResult};

/// Re-export commonly used types
pub mod prelude {
    pub use crate::bundle::{BundleBuilder, convert_message_to_bundle};
    pub use crate::converters::observation::ObservationConverter;
    pub use crate::converters::patient::PatientConverter;
    pub use crate::converters::practitioner::PractitionerConverter;
    pub use crate::error::{ConversionError, ConversionResult};
    pub use crate::mapping::{Mapping, MappingEngine};
    pub use crate::resources::*;
}
