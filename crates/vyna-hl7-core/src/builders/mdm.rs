//! MDM (Medical Document Management) message builders

use super::{MessageBuilder, generate_control_id};
use crate::{Version, error::Result, field::Field, message::Message, segment::Segment};

/// Builder for MDM^T01 - Original Document Notification
pub struct MdmT01Builder {
    base: MessageBuilder,
    sending_app: String,
    sending_facility: String,
    receiving_app: String,
    receiving_facility: String,
    control_id: Option<String>,
    processing_id: String,
    patient_id: Option<String>,
    patient_name: Option<(String, String)>,
    patient_class: Option<String>,
    document_type: Option<String>,
    unique_document_number: Option<String>,
    document_completion_status: Option<String>,
    observation_identifier: Option<String>,
    observation_value: Option<String>,
    result_status: Option<String>,
}

impl MdmT01Builder {
    pub fn new(version: Version) -> Self {
        Self {
            base: MessageBuilder::new(version, "MDM", "T01"),
            sending_app: String::new(),
            sending_facility: String::new(),
            receiving_app: String::new(),
            receiving_facility: String::new(),
            control_id: None,
            processing_id: "P".to_string(),
            patient_id: None,
            patient_name: None,
            patient_class: None,
            document_type: None,
            unique_document_number: None,
            document_completion_status: None,
            observation_identifier: None,
            observation_value: None,
            result_status: None,
        }
    }

    /// Set message control ID (auto-generated if not set)
    pub fn control_id(mut self, id: &str) -> Self {
        self.control_id = Some(id.to_string());
        self
    }

    /// MSH-11 Processing ID, HL7 table 0103: `P` production (the default),
    /// `T` training, `D` debugging.
    pub fn processing_id(mut self, id: &str) -> Self {
        self.processing_id = id.to_string();
        self
    }

    pub fn sending_application(mut self, app: &str) -> Self {
        self.sending_app = app.to_string();
        self
    }

    pub fn sending_facility(mut self, facility: &str) -> Self {
        self.sending_facility = facility.to_string();
        self
    }

    pub fn receiving_application(mut self, app: &str) -> Self {
        self.receiving_app = app.to_string();
        self
    }

    pub fn receiving_facility(mut self, facility: &str) -> Self {
        self.receiving_facility = facility.to_string();
        self
    }

    pub fn patient_id(mut self, id: &str) -> Self {
        self.patient_id = Some(id.to_string());
        self
    }

    pub fn patient_name(mut self, family: &str, given: &str) -> Self {
        self.patient_name = Some((family.to_string(), given.to_string()));
        self
    }

    pub fn document_type(mut self, doc_type: &str) -> Self {
        self.document_type = Some(doc_type.to_string());
        self
    }

    pub fn unique_document_number(mut self, number: &str) -> Self {
        self.unique_document_number = Some(number.to_string());
        self
    }

    /// PV1-2 Patient Class (required by the schema); no PV1 is emitted
    /// unless this is set.
    pub fn patient_class(mut self, class: &str) -> Self {
        self.patient_class = Some(class.to_string());
        self
    }

    /// TXA-17 Document Completion Status, HL7 table 0271 (required).
    pub fn document_completion_status(mut self, status: &str) -> Self {
        self.document_completion_status = Some(status.to_string());
        self
    }

    /// OBX-3 Observation Identifier; no OBX is emitted unless this is set.
    pub fn observation_identifier(mut self, id: &str) -> Self {
        self.observation_identifier = Some(id.to_string());
        self
    }

    /// OBX-5 Observation Value (document content for T02).
    pub fn observation_value(mut self, value: &str) -> Self {
        self.observation_value = Some(value.to_string());
        self
    }

    /// OBX-11 Observation Result Status (required when OBX is emitted).
    pub fn result_status(mut self, status: &str) -> Self {
        self.result_status = Some(status.to_string());
        self
    }

    pub fn build(mut self) -> Result<Message> {
        let control_id = self.control_id.unwrap_or_else(generate_control_id);

        let msh = self.base.create_msh(
            &self.sending_app,
            &self.sending_facility,
            &self.receiving_app,
            &self.receiving_facility,
            &control_id,
            &self.processing_id,
        )?;
        self.base.message.add_segment(msh);

        let evn = self.base.create_evn(self.base.trigger_event(), None)?;
        self.base.message.add_segment(evn);

        // PID segment
        let mut pid = Segment::new("PID");
        pid.add_field(Field::from_value("1"));
        pid.add_field(Field::from_value(""));
        pid.add_field(Field::from_delimited(
            self.patient_id.as_deref().unwrap_or(""),
        ));
        pid.add_field(Field::from_value(""));

        if let Some((family, given)) = &self.patient_name {
            pid.add_field(super::name_field(family, given));
        }

        self.base.message.add_segment(pid);

        // PV1 segment (PV1-2 patient class is schema-required)
        if let Some(class) = &self.patient_class {
            let mut pv1 = Segment::new("PV1");
            pv1.add_field(Field::from_value("1")); // Set ID
            pv1.add_field(Field::from_value(class)); // Patient Class
            self.base.message.add_segment(pv1);
        }

        // TXA segment
        let mut txa = Segment::new("TXA");
        txa.add_field(Field::from_value("1")); // Set ID
        txa.add_field(Field::from_delimited(
            self.document_type.as_deref().unwrap_or(""),
        )); // Document Type
        for _ in 3..12 {
            txa.add_field(Field::from_value(""));
        }
        txa.add_field(Field::from_delimited(
            self.unique_document_number.as_deref().unwrap_or(""),
        )); // TXA-12: Unique Document Number
        for _ in 13..17 {
            txa.add_field(Field::from_value(""));
        }
        txa.add_field(Field::from_value(
            self.document_completion_status.as_deref().unwrap_or(""),
        )); // TXA-17: Document Completion Status

        self.base.message.add_segment(txa);

        // OBX segment (document content for T02, status details for T04)
        if let Some(identifier) = &self.observation_identifier {
            let mut obx = Segment::new("OBX");
            obx.add_field(Field::from_value("1")); // Set ID
            obx.add_field(Field::from_value("TX")); // Value Type
            obx.add_field(Field::from_delimited(identifier)); // Observation Identifier
            obx.add_field(Field::from_value("")); // Observation Sub-ID
            obx.add_field(Field::from_value(
                self.observation_value.as_deref().unwrap_or(""),
            )); // Observation Value
            for _ in 6..11 {
                obx.add_field(Field::from_value(""));
            }
            obx.add_field(Field::from_value(
                self.result_status.as_deref().unwrap_or(""),
            )); // OBX-11: Result Status
            self.base.message.add_segment(obx);
        }

        Ok(self.base.build())
    }
}

/// Builder for MDM^T02 - Original Document Notification and Content
pub struct MdmT02Builder {
    base: MdmT01Builder,
}

impl MdmT02Builder {
    pub fn new(version: Version) -> Self {
        let mut base = MdmT01Builder::new(version);
        base.base = MessageBuilder::new(version, "MDM", "T02");
        Self { base }
    }

    /// Set message control ID (auto-generated if not set)
    pub fn control_id(mut self, id: &str) -> Self {
        self.base = self.base.control_id(id);
        self
    }

    /// MSH-11 Processing ID, HL7 table 0103: `P` production (the default),
    /// `T` training, `D` debugging.
    pub fn processing_id(mut self, id: &str) -> Self {
        self.base = self.base.processing_id(id);
        self
    }

    pub fn sending_application(mut self, app: &str) -> Self {
        self.base = self.base.sending_application(app);
        self
    }

    pub fn sending_facility(mut self, facility: &str) -> Self {
        self.base = self.base.sending_facility(facility);
        self
    }

    pub fn receiving_application(mut self, app: &str) -> Self {
        self.base = self.base.receiving_application(app);
        self
    }

    pub fn receiving_facility(mut self, facility: &str) -> Self {
        self.base = self.base.receiving_facility(facility);
        self
    }

    pub fn patient_id(mut self, id: &str) -> Self {
        self.base = self.base.patient_id(id);
        self
    }

    pub fn patient_name(mut self, family: &str, given: &str) -> Self {
        self.base = self.base.patient_name(family, given);
        self
    }

    pub fn document_type(mut self, doc_type: &str) -> Self {
        self.base = self.base.document_type(doc_type);
        self
    }

    pub fn unique_document_number(mut self, number: &str) -> Self {
        self.base = self.base.unique_document_number(number);
        self
    }

    pub fn patient_class(mut self, class: &str) -> Self {
        self.base = self.base.patient_class(class);
        self
    }

    pub fn document_completion_status(mut self, status: &str) -> Self {
        self.base = self.base.document_completion_status(status);
        self
    }

    pub fn observation_identifier(mut self, id: &str) -> Self {
        self.base = self.base.observation_identifier(id);
        self
    }

    pub fn observation_value(mut self, value: &str) -> Self {
        self.base = self.base.observation_value(value);
        self
    }

    pub fn result_status(mut self, status: &str) -> Self {
        self.base = self.base.result_status(status);
        self
    }

    pub fn build(self) -> Result<Message> {
        self.base.build()
    }
}

/// Builder for MDM^T04 - Document Status Change Notification
pub struct MdmT04Builder {
    base: MdmT01Builder,
}

impl MdmT04Builder {
    pub fn new(version: Version) -> Self {
        let mut base = MdmT01Builder::new(version);
        base.base = MessageBuilder::new(version, "MDM", "T04");
        Self { base }
    }

    /// Set message control ID (auto-generated if not set)
    pub fn control_id(mut self, id: &str) -> Self {
        self.base = self.base.control_id(id);
        self
    }

    /// MSH-11 Processing ID, HL7 table 0103: `P` production (the default),
    /// `T` training, `D` debugging.
    pub fn processing_id(mut self, id: &str) -> Self {
        self.base = self.base.processing_id(id);
        self
    }

    pub fn sending_application(mut self, app: &str) -> Self {
        self.base = self.base.sending_application(app);
        self
    }

    pub fn sending_facility(mut self, facility: &str) -> Self {
        self.base = self.base.sending_facility(facility);
        self
    }

    pub fn receiving_application(mut self, app: &str) -> Self {
        self.base = self.base.receiving_application(app);
        self
    }

    pub fn receiving_facility(mut self, facility: &str) -> Self {
        self.base = self.base.receiving_facility(facility);
        self
    }

    pub fn patient_id(mut self, id: &str) -> Self {
        self.base = self.base.patient_id(id);
        self
    }

    pub fn patient_name(mut self, family: &str, given: &str) -> Self {
        self.base = self.base.patient_name(family, given);
        self
    }

    pub fn document_type(mut self, doc_type: &str) -> Self {
        self.base = self.base.document_type(doc_type);
        self
    }

    pub fn unique_document_number(mut self, number: &str) -> Self {
        self.base = self.base.unique_document_number(number);
        self
    }

    pub fn patient_class(mut self, class: &str) -> Self {
        self.base = self.base.patient_class(class);
        self
    }

    pub fn document_completion_status(mut self, status: &str) -> Self {
        self.base = self.base.document_completion_status(status);
        self
    }

    pub fn observation_identifier(mut self, id: &str) -> Self {
        self.base = self.base.observation_identifier(id);
        self
    }

    pub fn observation_value(mut self, value: &str) -> Self {
        self.base = self.base.observation_value(value);
        self
    }

    pub fn result_status(mut self, status: &str) -> Self {
        self.base = self.base.result_status(status);
        self
    }

    pub fn build(self) -> Result<Message> {
        self.base.build()
    }
}
