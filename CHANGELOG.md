## [Unreleased]

### Changed

- `vyna-hl7-testpanel` is marked `publish = false`: it is an example application and was never on crates.io. Its README gives the install command for a checkout

## [0.13.0] - 2026-12-25

### Changed

- **Breaking:** dates and times are types of `jiff` 1, not of `chrono`, which is no longer maintained (RUSTSEC-2026-0543). This concerns the date fields of `z_segment!`, `creation_datetime` of the batch and file headers, `Hl7Date`, `Hl7Time`, `Hl7DateTime` and the functions of `vyna_hl7_core::types`:

  | Before (`chrono`) | Now (`jiff`) |
  |---|---|
  | `NaiveDate` | `civil::Date` |
  | `NaiveTime` | `civil::Time` |
  | `NaiveDateTime` | `civil::DateTime` |
  | `DateTime<Utc>` | `Timestamp` |

- **Breaking:** `Hl7DateTime::to_utc` returns an `Option`. An instant ends on 9999-12-30, so `99991231` ("no end date") has none. A `Timestamp` field of `z_segment!` refuses this value; `civil::DateTime` and `civil::Date` hold it
- **Breaking:** `AdtA17Builder` and `RichAdtA17Builder` build a swap of two patients: `second_patient_id`, `second_patient_name`, `second_patient_class`, `second_assigned_location` and so on describe the second. `build()` is an error when either patient has no identifier, name or class. Before, the message held one patient, which no version of HL7 allows
- **Breaking:** builders do not make up what only the sender can know:
  - `MfnM01Builder` needs `master_file_id`; it was `LOC`
  - `QbpQ11Builder`, `QbpQ15Builder` and `RspK11Builder` need `query_name`; it was a query of the US CDC (`Z44`) or an invented one
  - A `Diagnosis` of `RichRefI12Builder` and `RichBarP01Builder` needs `diagnosis_type`; it was `A`, admitting. Without `coding_method` the code has no coding system; it was `I10`
  - `RasO17Builder`, `RdsO13Builder` and `RgvO15Builder` send the order control `RE`, the default of the standard, not `NW`, which orders the drug anew
  - `RichMdmT02Builder` names the content by its document type (or `content_identifier`), not by a made-up `DOCUMENT` code, and the content of an unfinished document is `P`, not `F` (or `content_status`)
  - The QBP builders set no limit in RCP-2 unless you do; answers were cut at 1, 50 or 100 records
  - The RSP builders answer `NF` when the hit count is 0, not `OK`
- **Breaking:** FHIR resources hold no invalid addresses. An assigning authority or coding system without a known address was written as `urn:oid:HOSP` or `urn:oid:LOCAL`, which are not OIDs. Now `Identifier.system` is set only from an OID, UUID or URL of the message, or from an address the site registers with `register_assigning_authority`; the name goes to `assigner.display`. `Coding.system` is set only for a system with a published address, or one registered with `register_coding_system`; else it is left out. `convert_coding_system` returns an `Option`, and `convert_coding_system_opt` is gone
- FHIR coding systems follow HL7's registry: `HL7nnnn` has an address only where HL7 publishes the table, `SNM` is SNOMED International and not SNOMED CT, `I9` is the ICD-9 of WHO and `I9C` the US one, and `I10P` has the address of CMS. A code of an unknown system is no longer given the address of the table its field is bound to
- **Breaking:** strict validation warns about a code that is not in a user-defined table, where HL7 only suggests values and a site may add its own; it was an error, so `ICU` as a hospital service (PV1-10) was refused. This includes sex (0001) and patient class (0004). HL7's own tables are enforced as before. `ValidationContext::with_user_table_value(Severity::Error)` restores the error for all of them, `Hl7Table::user_defined = false` for one. `ValidationContext` and `Hl7Table` have a new field each, and the built-in rule for PV1-2 is a warning
- **Breaking:** the rich builders put a text without a code in component 2 (`^Buddhism`), as the standard has it, not in component 1, which is for codes. This concerns `CodedValue::text` (PID-10, 15, 16, 17, 22, 28 and NK1-20), AL1-3, OBR-4, OBX-3 and RF1-10. A receiver that reads the text from component 1 finds it empty
- **Breaking:** `RdeO11Builder` and `RichRdeO11Builder` send the order control `RE` unless you set another, the default of the standard for an encoded order; it was `NW`
- **Breaking:** `DispenseEvent` of `RichRdsO13Builder` has `refills_remaining`, `dosage_form`, `strength` and `strength_unit` in place of `quantity_dispensed` and `actual_strength`. The quantity went to RXD-8, where the standard has the number of refills left, so 30 tablets read as 30 refills; it belongs in `actual_dose` (RXD-4). The strength went to RXD-6, the dosage form
- **Breaking:** `PharmacyPrescription` has a new field, `frequency_text`, for the frequency in words; `frequency` is a code (`BID`). See "Fixed"
- **Breaking:** FHIR codes follow the ConceptMaps of HL7's v2-to-FHIR guide, in both directions. Among the changes:
  - Marital status `A`, separated, is `L`; it was `A`, which is *annulled* in FHIR
  - The severity of an allergy (AL1-4) goes to the reaction as well, with AL1-5 as its manifestation. Moderate is no `criticality`; it was `low`
  - `PID-8` `A` and `N` are `other`. A mobile phone is one (`PRS`, `CP`), and the uses of names and addresses are those of tables 0200 and 0190
  - Result status `I`, `O` and `N`, and order status codes, map as HL7 says. `RQ` stays `revoked`, where the guide has `active`: the order was replaced
- **Breaking:** `Quantity.system` and `code` are set only when the units name a known coding system (`mg/dL^^UCUM`). Every unit was marked as UCUM, also `DEGF`, `lb` or none
- Query names of the QBP and RSP builders are codes of table 0471 (`Q22^Find Candidates^HL70471`); `HL7` is not a coding system
- Dependencies are at their latest versions; `chrono` is gone, and with it the `cargo deny` exception for RUSTSEC-2026-0543
- Webhook and FHIR `Bundle` timestamps end in `Z`, not `+00:00`
- FHIR `Patient` has an `id`, from PID-3-1, so the references to it resolve. An ID that FHIR does not allow is written in a form it does (`A/1` becomes `A-2f1`), the same in resources and references
- `Redactor::safe_harbor` covers 58 segments; it was 34. Messages that pass through it lose more fields than before
- `SftpTransport` connects again after a lost connection, like FTP
- Code generation puts `MSA`, `MRG`, `TQ1` and `RXR` where the standard has them

### Added

- `is_null()` on `Field`, `Repetition`, `Component` and `SubComponent`, and `NULL_VALUE`
- The example programs send `ADT^A01` and other structured values with their separators; 15 of them sent `ADT\S\A01`, which no receiver reads as a message type. Two examples of `vyna-hl7-custom` stopped with an error
- The examples in the READMEs compile against the API as it is; many in the main README and those of `core`, `parser`, `validator`, `conformance`, `custom` and `transform` called functions that do not exist
- FHIR: a marital status with a text and no code (PID-16 `^Married`) is kept, in both directions
- FHIR: the alternate code of a coded field is a second `Coding`, and its original text (component 9) the `text`; both were lost
- `Condition::in_segment` and `PredicateEvaluator::evaluate_in_segment` in vyna-hl7-conformance
- `processing_id` and `control_id` on every message builder. 26 of them always marked their messages `P`, production, also those of a test system
- `vyna_hl7_fhir::converters::identifiers` and `register_assigning_authority`, `register_coding_system`: the addresses of a site
- `ImmunizationEvent::administered_amount` and `administered_units`; the amount was always `999`, unknown
- Fuzz targets `readers`, `formats`, `access`, `consumers` and `framing`

### Fixed

- **`RichOmpO09Builder` never sent the frequency of a prescription, and `RichRdeO11Builder` sent it in RXE-22**, the time unit of an infusion rate. It is in TQ1-3 now, or before 2.5 in ORC-7 and RXE-1. The laboratory builders use ORC-7 before 2.5 too, which has no TQ1
- **`RichSiuS12Builder` sent AIP-9 without a unit**, which means seconds: 30 minutes read as 30 seconds. AIP-10 says `min` now, and `duration_minutes` of the builder, which was dropped, is in SCH-9 and SCH-10
- **The null value `""`, with which HL7 deletes a value, was treated as text.** Validation refused it in dates, numbers and coded fields; FHIR resources held `""` as a name or code; `Redactor` replaced it by a pseudonym
- Free text in RXE-7, RXO-7, RXA-9 and RXA-18 of the rich pharmacy builders is in component 2, as the standard asks; in component 1 it was a code
- Validation refused real codes:
  - A drug code with a coding system other than CVX (`00093-0058^Lorazepam^NDC`) in RXE-2, RXA-5, RXD-2 and RXG-4, which was held to the table of vaccines
  - Any procedure in PR1-3 and FT1-25, any US state in PID-20 and ACC-4, any procedure modifier and any revenue code. HL7 has no values for tables 0088, 0333, 0340, 0347 and 0456, or only examples
  - An `ID` value without a table with characters such as `/` (`mg/dL` in OBX-6, up to 2.3.1)
- **Validation measured the length of all repetitions together.** The maximum is that of one repetition, in every version: a patient with six identifiers in PID-3 was refused as too long
- Validation for 2.1 to 2.4 follows the database HL7 Europe publishes, checked against the text of 2.3 and 2.4:
  - 2.3: 79 fields that may repeat were refused when they did, among them PID-5, PID-10, PV1-7, PV1-8, NK1-35, IN1-3 to IN1-5 and OBX-16. ORC-7, OBR-27, OBX-2, EVN-1, SCH-1, AIL-3, RXO-1, RXO-2 and RXO-4 are not required. The fields of 2.3.1 are there (ORC-20 to ORC-24, OBR-44, OBR-45, MSH-20, …), `ORM^O01` may have RXR and RXC, `ORU^R01` NK1
  - 2.4: OBX-8, OBX-10, OBX-16 and PID-38 may repeat, and `DFT^P03` may have ACC. OBX-9 may not repeat
  - 2.3 and 2.4: no component is required, as those versions say; `^^^HOSP^MR` was refused
  - 2.1: coded fields are checked against their tables. FT1-14 is not required, RX1-25 is a time, OBX-5 is required
  - 64 codes that 2.2 to 2.4 define and later versions dropped are valid
- Validation refused valid messages. The schemas now agree with the text of the standard for 2.5.1, 2.6, 2.7 and 2.8:
  - OBX-2 holds three characters (`CWE`, `XPN`), from 2.3 on
  - `ADT^A17` has two patients, each with a visit, from 2.2 on
  - 2.6: lengths are those of 2.6 (199 for MSH-10, 427 for order numbers); many were those of 2.5
  - 2.7 and 2.8: there is no maximum length where the standard sets none, and OBX-2 and OBX-4 are not required
  - 2.8: PRB-1, GOL-1, PTH-1, PRT-2 and ROL-2 use table 0287, not 0206
  - Table 0396 (coding systems) is the current one of HL7, which the standard refers to: ICD-10-CM (`I10C`) and 70 more are valid. A local system may have a name of any length after `99` (`99ROCHE`); it had to be three characters
  - Table 0742 has its two-digit codes
  - 2.6 to 2.8: fields that do not repeat (OBX-23 to OBX-26, RF1-13 to RF1-25, AUT-13 to AUT-29) no longer may
- The built-in rules for OBR-25, OBX-2, OBX-11 and ORC-1 know every code of their tables; `CWE` in OBX-2 was refused
- `is_known_segment_id` has every segment HL7 publishes up to 2.9.1 (`GSP`, `GSR` and `GSC` are new), and not `QCK`, which is a message type
- **De-identification left data in:** `Redactor` skipped a value behind an empty first subcomponent (`&van&Beethoven`), and `safe_harbor` missed fields of the segments it covers (PID-40, NK1-40, IN1-11, OBX-24, …) and parts of addresses, timings and date ranges
- `AckBuilder` answers with the whole MSH-3 to MSH-6: `LAB^1.2.3^ISO` was answered as `LAB`. An empty MSH-11 gives `P`. A `^`, `&` or `~` in an error text is text
- Builders write segments in the order of the standard: PID before RGS in SIU, AIL before AIP, PRD before PID in REF, MRG before PV1 in ADT
- Builders: PID-3, MRG-1, application and facility names, order and visit numbers, locations and phone numbers keep their components. `7^^^MRN` was sent as `7\S\\S\\S\MRN`
- `RichOruR01Builder` gives OBX-5 the shape of OBX-2, like `OruR01Builder`
- `AdtA40Builder`, `RichBarP01Builder` and `RichVxuV04Builder` leave out PV1, DG1, RXR and OBX when there is nothing to put in them
- Conformance: a condition such as `OBX-2 = 'NM'` reads the OBX it is about, not the first one of the message
- Version conversion reports a value behind an empty subcomponent as lost
- Templates: with several segments of one kind in a child, the nth is merged with the nth of the base; all were merged into the first
- FHIR: order numbers carry their type (`PLAC`, `FILL`, `PGN`) and authority; the visit number, accession and specimen identifiers have theirs. An assigning authority with only a universal ID (`&1.2.3&ISO`) is read. In the other direction the codes are those of table 0396 (`I10`, `I9C`, `C4`), not `ICD10`, `ICD9` and `CPT`
- FHIR: a time without a zone gets the zone of MSH-7, and one without seconds gets `:00`. FHIR allows neither to be absent
- FHIR: ICD-10-CM (`I10C`), `I9CDX`, `I9CP` and `UCUM` have their systems; `I10C` became `urn:oid:I10C`. In the other direction ICD-10-CM and ICD-10-PCS became plain ICD-10, a different code system. The text of a coded value is kept where its coding has no display
- `metrics_middleware` and `record_hl7_message_metrics` made a time series for every path, method and message type a client sent, and kept it for good. The path is now that of the route (`/patients/{id}`) or `unmatched`; other made-up values are `OTHER`
- Derive macros accept `std::option::Option<T>` and `std::vec::Vec<T>` for segments
- XML: characters XML does not allow in text are written as character references where that is possible, and are an error where it is not. A segment ID that starts with a digit gives a valid element name
- Parsers: field numbers after a trailing separator are right in the streaming parser, and `MSH|^~\&# ` with a space at its end is accepted by both parsers
- `FileQueue`: a move that a crash interrupted is finished at the next start, message order survives a counter with more digits, and dead letters are not read at every dequeue
- `MllpPool` gives out no connection that is closed or has unread data
- `Intake` reads a file with several batches, and trailers without a header, without losing messages
- `FtpTransport` tries every address of the server when it connects again
- `HttpServer` keeps running after a failed TLS handshake
- `format_datetime` refuses a second of 60, like `format_date` and the parser
- A de-identified date that is shifted past the year 9999 or before 0000 is removed. It was written as `+100000101`, which is not an HL7 date
- The HTTP `Date` header has the form RFC 9110 asks for, with `GMT` and not `+0000`

## [0.12.0] - 2026-12-23

### Added

- `Delimiters::truncation_character`: MSH-2 may have the fifth character HL7 v2.7 allows (`^~\&#`). It is kept and written back; it separates and escapes nothing
- `MllpReadHalf::receive_payload_opt`: the bytes of a message, neither decoded nor parsed, for receivers that answer messages they cannot parse
- `Encoding::decode_lossy` and `SubComponent::decode_lossy`
- `is_known_segment_id` in vyna-hl7-parser: whether an ID is a segment of the HL7 standard

### Fixed

- Formatting and character set escapes (`\.sp\`, `\.in+4\`, `\.ti-2\`, `\.ce\`, `\.fi\`, `\.nf\`, `\C2842\`, `\M242A42\`) are valid HL7 and no longer an error. They stay in the value as written and are written back
- A value read from a message is encoded exactly as it was received until it is changed. `\.br\` was written as `\X0A\`, `\H\` and `\N\` were dropped, and `\Z01\` was written as `\E\Z01\E\`
- With `preserve_invalid_escapes`, an escape character that starts no sequence (`C:\temp`) no longer keeps the escapes after it from being decoded
- A `BHS` or `FHS` segment inside a message is read as the header it is written as; its first two fields were lost on encode
- The v2.7 and v2.8 schemas allow the truncation character: MSH-2 may have five characters
- `TerserMut::set_composite` with a repetition (`PID-3(2)`) replaces that repetition only; it cleared the whole field. It has the limits of `set`: no write to MSH-1 or MSH-2, no index above the cap
- FHIR `Observation`: an SN becomes a quantity (with its comparator), a range or a ratio, in both directions. `>^100` became the text `>`, and `^100` had no value. Repetitions of OBX-5, and components of types without a FHIR value of their own, are kept as text; only the first was. `NaN` and `inf` are errors, not a quantity without a value. A TM without seconds is converted
- FHIR `Observation` and `DiagnosticReport`: a status the sender did not call final is no longer `final`. OBX-11 `O` is `registered`, OBR-25 `A` is `partial`, and codes without a FHIR status are `unknown`
- FHIR `Patient`: PID-24 and PID-25 give one `multipleBirth[x]`, not two, which is invalid; a middle name without a given name is kept
- XML decoding keeps the spaces next to an entity: `Smith &amp; Jones` was read as `Smith&Jones`
- `MessageQueue::enqueue_message` stores the message in the character set of its MSH-18, and refuses one that does not fit; it was always UTF-8
- Shift_JIS and EUC-JP: `¥` and `‾` are refused as unmappable. They were written as `\` and `~`, which are delimiters to the reader
- Transformation rules accept segment IDs with digits (`PV1-3`, `IN1-4`)
- `MllpPool`: a send that is cancelled gives its place in the pool back. After `max_connections` of them the pool was blocked for good
- `Poller` reads a new file with the path, size and time of one it has archived, quarantined or deleted; it was skipped
- `FtpTransport` connects again after a command that timed out, was cancelled or lost its connection. The late reply was taken for the answer to the next command, so a file could be reported deleted that was not
- `FtpTransport::delete` is an error when the server refuses and the file is still there. Reply 550 always counted as "no such file", so `Poller` took a file it may not delete for settled; it now reports the error and tries again, like SFTP
- `Intake` accepts a BTS-1 or FTS-1 with spaces around the number, like the parser
- `Batch::encode_with_separator` and `File::encode_with_separator` use the separator inside the messages too
- A WebSocket response that its MSH-18 character set cannot hold is an error frame, not UTF-8 bytes
- The `if_then` and `dependent_fields` rules check every occurrence of a segment, like `field_valued`; only the first `OBX` was checked
- The CLI and the WASM JSON show fields 1 and 2 of `BHS` and `FHS` as they are, not escaped
- `logging_middleware` does not put the correlation ID of a waiting request on the log lines of others
- The `http_active_connections` metric counts down when a client goes away before the response
- `Terser::get_composite` returns the whole field, subcomponents included, and escapes its values, so `set_composite` puts back what was read. `A&B` was read as `A`, and a `^` in a value became a separator
- `MemoryQueue` and `FileQueue`: a message whose lease expires on its last delivery goes to the dead letters. It was delivered again without end
- FHIR: a deleted or cancelled record is no longer current. RXA-21 `D`, PRB-1 `DE`, DG1-21 `D` and PR1-20 `D` are `entered-in-error`; ORC-1 cancel, discontinue and replace codes are `revoked`, and hold codes `on-hold`, where ORC-5 is empty. ORC-5 and RXA-20 codes without a FHIR status are `unknown`; an `Immunization` has no such status, so there they are an error. RXA-6 `999` (amount unknown) is not a dose of 999
- FHIR `Condition`: a resolved problem (PRB-14, or PRB-9 with a date) is `resolved` with an `abatementDateTime`; it was `active`
- Lenient parsing keeps a line that starts with the field separator as a segment with an empty ID, with its fields. Other text without an ID is reported as `SKIPPED_SEGMENT`. Both were lost with only an `EMPTY_SEGMENT` warning
- `ParseWarning::location` is the index of the segment; it was 0 for most warnings
- `validate_segment_ids` knows 38 more segments (`BUI`, `EQP`, `ITM`, `QCK`, `TCC`, …)
- Builders: a patient name is text in every builder, as in ADT. A `&`, `^` or `~` in a name was read as structure
- `QryA19Builder` writes QRD-8 as ID, family, given; the family name was in the place of the ID, and the ID was dropped
- `AckBuilder`, the pharmacy, DFT and QRY builders and the batch and file headers mint every timestamp from UTC, like MSH-7 of the other builders (with `with_local_timestamps` where the builder has it). They used local time, so one message could hold both
- Template validation checks required components in every repetition, and not in an optional field that is empty
- Code generation leaves out fields 1 and 2 of `BHS` and `FHS`, which the derive macros refuse
- Test panel: messages are sent and uploaded in the character set of their MSH-18; the MLLP server answers every frame it receives at once; Download fetches the file that is selected after the list changed; a server can be restarted at once; only a single FHIR resource is sent; room and bed are in their own components of PV1-3; an incomplete HTTP request is an error

### Changed

- **Breaking:** `Delimiters` has a new public field and `SubComponent` a private one, so neither can be built from a literal without `..`. Subcomponents compare by `value`
- **Breaking:** the FHIR `Quantity` has a new public field, `comparator`, and `Condition` has `abatement_date_time`
- **Breaking:** a segment ID with lower-case letters (`pid|1`, or report text such as `the|x`) is an error, as `Segment::validate_id` now says too. With `allow_non_standard_segment_ids` it is accepted with a warning
- `Encoding::encode` writes `\.sp\`, `\C2842\`, `\Z01\` and the like as they are; it escaped their backslashes
- Delimiters must be ASCII punctuation. A line break, a letter or a digit was accepted, and the message could not be read back
- Parsing takes room for one value per field and not for four; it is faster on typical results
- Encoding writes into one buffer instead of one per value, and takes less than half the time
- A header segment (`MSH`, `BHS`, `FHS`) after the first of a message must repeat its delimiters or be the bare id. Anything else (`MSH|x`) was accepted, and lost on encode
- Parse errors and warnings do not quote the message, which can be patient text; an unknown segment ID of three characters is still named. Errors about segments and escape sequences give the number of the segment
- Dependencies are at their latest versions, among them `russh` 0.67, `russh-sftp` 4, `suppaftp` 13, `quick-xml` 0.43, `serde-saphyr` 3.1, `jsonwebtoken` 12, `metrics` 0.25 and `egui` 0.38. A JWT configuration with an empty HMAC secret is now refused
- `cargo deny` has an exception for RUSTSEC-2026-0543 (`chrono` is unmaintained; there is no fixed version). Only VynaHL7 itself still uses it; the move to `jiff` is planned for 0.13.0
- `Debug` of a `SubComponent` shows its `value` only, not the received text, which a caller may have redacted by assigning `value`

## [0.11.3] - 2026-12-21

### Added

- Distinct MLLP receive-path error variants in vyna-hl7-core, so downstream callers can stop matching on error wording: `Error::MllpMessageTooLarge { limit, actual }`, `Error::MllpReadTimeout { after, buffered }` (`buffered == 0` means an idle peer, `> 0` a stalled mid-frame sender; the bytes stay buffered for reassembly), and `Error::MllpTruncatedFrame { buffered }` for EOF mid-frame (clean EOF is still `Error::Network`)

### Fixed

- MLLP frame reassembly is linear, not O(n²): the end-of-frame scan now resumes where the previous socket read left off (`MllpClient`/`MllpConnection`/`MllpReadHalf`/`MllpCodec`), so a multi-megabyte frame no longer burns the read timeout in scan time before the size cap can engage (SIT FIND-003: an 11 MB frame against the 10 MB cap with a 30 s timeout failed fast instead of reporting a bare timeout)
- `receive_message` delivers an already-buffered complete frame without arming the read timeout, and the timeout error carries the pending-buffer count instead of a context-free message
- Outbound oversize sends now report `Error::MllpMessageTooLarge` (was `Error::Mllp`), matching the inbound variant

### Changed

- **Error variants:** MLLP read timeouts now surface as `Error::MllpReadTimeout` (was `Error::Network("Read timeout …")`), oversize frames as `Error::MllpMessageTooLarge` (was `Error::Mllp("… exceeds maximum size …")`), and EOF mid-frame as `Error::MllpTruncatedFrame` (was `Error::Mllp("… mid-frame …")`). Rendered messages keep the old key phrases (`exceeds maximum size`, `mid-frame`, `bytes buffered`), but callers matching on the old variants must update their matches

## [0.11.2] - 2026-10-27

### Added

- `Debug` for `MllpServer`, `MllpClient` and `MllpConnection` (vyna-hl7-mllp), so downstream tests can assert bind/connect errors with `unwrap_err`
- `is_tls` and `peer_certificate` channel introspection on `MllpClient`/`MllpConnection`: the server side observes the mTLS client leaf certificate for audit-actor identity; `tls::CertificateDer` re-exported for the return type
- `TlsClientConfig::builder` / `TlsServerConfig::builder` with optional `crypto_provider` pinning, so applications can select a rustls `CryptoProvider` per connection without installing a process-global default (`tls::CryptoProvider` re-exported)

### Fixed

- Documented the TLS 1.3 handshake timing on `MllpClient::connect_tls` / `connect_tls_with_config`: `Ok` means the client's handshake flight completed, so against an mTLS server a missing or rejected client certificate surfaces on the first `send_message`, not at connect time

## [0.11.1] - 2026-10-27

### Added

- `TerserMut::set_composite` (port of the rs7 API dropped in the move): whole-field paths replace the entire field decoding `^`/`&` separators, the write mirror of `get_composite`; component-scoped paths delegate to `set`
- `MllpConnection::into_split` with `MllpReadHalf`/`MllpWriteHalf` for full-duplex use (read half keeps the persistent receive buffer incl. bytes already past the last frame; `receive_message_opt` treats timeout as idle), and `MllpConfig::post_accept_hook` (`PostAcceptHook`, `with_post_accept_hook`) run on the raw `TcpStream` before the TLS handshake for socket options such as keep-alive

## [0.11.0] - 2026-10-16

### Fixed

- TLS configurations no longer infer the rustls `CryptoProvider`: the `TlsClientConfig`/`TlsServerConfig` constructors in vyna-hl7-mllp and vyna-hl7-http build on an explicit provider (an installed process default wins, else `aws-lc-rs`), so downstream builds enabling both `aws-lc-rs` and `ring` no longer panic at construction
- MSH-18 multibyte declarations decode again: `SHIFT_JIS` (plus `SHIFT-JIS`/`SJIS`), `EUC-JP`, `EUC-KR` (plus `KS X 1001`), `GB 18030-2000` (plus `GB18030`), `BIG-5` (plus `BIG5`), and `ISO IR14`/`ISO IR87`/`ISO IR159` (via ISO-2022-JP); `ISO IR6` parses as UTF-8

## [0.10.0] - 2026-10-15

### Added

- `builders::rich` completeness layer in vyna-hl7-core: rich clinical builders ported from the retired rs7 workspace (ADT, SIU, DFT, ORU, MDM, pharmacy, laboratory, billing, referral) with full demographics/visit/allergy/NK1 payloads, carrying forward rs7 sender payloads (see Changed for deliberate wire differences); per-trigger builders stay the recommended entry point for simple needs
- `Terser::message` accessor and `Terser::get_composite` (full `^`-joined composite for component-less paths)

### Changed

- **Wire behavior:** all message builders now mint MSH-7/EVN-2 from UTC (was local time) and declare `UNICODE UTF-8` in MSH-18 by default (was MSH-12 unless opted in); `with_local_timestamps` / `without_character_set` restore the old shapes. Rich ADT emits AL1 after PV1 per the ADT_A01 structure.

### Fixed

- Strict validation no longer rejects table-defined values that fall outside the generic datatype pattern: table membership governs, so the canonical MSH-18 declaration `UNICODE UTF-8` (table 0211) validates instead of raising an ID-format error

## [0.9.1] - 2026-10-15

### Added

- mllp/http TLS PEM-bytes constructors (`with_ca_cert_pem`, `with_mtls_pem`, `new_pem`) for TLS material sourced from in-memory PEM (port of the rs7 API dropped in the move)

## [0.9.0] - 2026-10-15

### Added

- `Field::from_delimited_with` splits composite values on custom MSH-2 separators
- `Segment::new_header`/`new_header_with` push MSH/FHS/BHS delimiter placeholders; `is_header` identifies header segments; `try_encode` rejects placeholder-less headers instead of dropping content
- Streaming parser honors `ParserConfig`: `parse_streaming_with_config`, `process_with_handler_with_config`, `StreamingMessageBuilder::with_config`/`warnings`/`finish_with_warnings`
- `TerserQuery::try_get_if` returns `Err` on malformed paths instead of panicking
- FHIR `converted_segment_ids`/`skipped_segment_ids` report which segments bundle conversion drops
- WASM `validateMessageWithMode` (strict/standard/lenient parity with the CLI), `mode()`/`schemaApplied()` on results, receiving app/facility in message JSON
- `fuzz/` cargo-fuzz harness (`parse` and `roundtrip` targets plus a seed corpus) with a weekly scheduled CI workflow
- `cargo-deny` supply-chain gate (`deny.toml` + CI `supply-chain` job covering advisories, licenses, bans, sources)

### Fixed


- Packaging blockers for crates.io: testpanel/macros path-only deps now use workspace deps, root facade made publishable, per-crate LICENSE copies, READMEs for batch/codegen/convert/queue/redact/testpanel/xml, `rust-version` 1.91 everywhere
- Panic elimination: parser lenient short-input OOB, streaming byte-slicing, delimiters/datetime slicing, batch intake non-ASCII slicing, FHIR date/datetime guards (all converters + mapping engine), conformance predicate non-ASCII/quote panics, terser bulk wildcard panics — all return `Err` now
- Silent data corruption now fails loud: XML decoder rewritten (repetitions, subcomponents, 4-part names round-trip), FHIR condition indexes, `obs-{OBX-1}` report refs, unparseable NM/amount values error, `Bundle::add_resource` propagates failures, reverse encounter PV1-4/PV1-10, template component positions and whitespace placeholders
- `TerserMut::set` gap-fills missing segment occurrences with a documented roundtrip contract; `CachedTerser`/`Terser` missing-vs-malformed behavior unified and documented
- Redactor gains `unmatched_rules()` (typo'd rules detectable) and `InvalidRule` for field/component 0; Safe Harbor free-text/Z-segment gap documented with locking tests
- Credential leaks closed: redacting `Debug` impls for FTP/SFTP/HTTP auth types; constant-time API key compare
- Unbounded buffering capped: HTTP response size, FTP/SFTP/poller file limits, queue depth caps, WebSocket binary size checks; blocking fs moved to `spawn_blocking`; FTP/SFTP command timeouts
- CLI `validate` exits 1 on invalid messages; `extract` rejects malformed paths on stderr; proc macros emit spanned errors instead of panicking; dead code removed (`PooledConnectionGuard`, reqwest-retry/middleware deps)
- XML root element uses the full MSH-9 value (`ADT_A01`, not `ADT`); repetitions always encode (empty ones as empty elements) so positions survive round-trips
- Remaining byte-slicing panics eliminated (core date/timestamp helpers, custom datetime helpers, transform date formatters)
- Poller redrops reprocess (composite settled keys + listing reconciliation); per-file failures collected into `PollReport::errors` instead of aborting the poll
- `WebhookConfig` Debug redacts header values; testpanel verifies TLS certs and SSH host keys by default with explicit opt-outs
- Predicate parsing ignores quoted keyword/operator lookalikes; `validate` rejects unrecognized `--hl7-version` values
- FHIR invalid-datetime rule documented (strict primary timestamps, lenient ancillary ones); stale README version pins and private-repo wording fixed
- Minor review round: dead core error variants removed; streaming/transform panics return errors; transform path validation accepts mid-path repetitions; convert guards field-0 moves; terser value resolution deduplicated; group `from_pattern` API; MDM^T02 identity fixed; CLI rejects unknown formats; MLLP pool documents manual cleanup and gains `with_cleanup_interval`; READMEs/docs corrected (1-based terser paths, builder APIs, schema coverage, MSRV)
- Third review round (23 majors): streaming parser gains line-split/escape/delimiter parity with the regular parser; `continue_on_error` surfaces skipped segments as `SKIPPED_SEGMENT` warnings; version-convert moves merge into occupied targets as repetitions; whole-field `TerserMut::set` clears stale components; missing QAK-2 no longer means success; template trigger-event check fixed with a real parsed fixture; custom `Vec`/`String` parses error instead of dropping/truncating; HTTP builders preserve TLS+HTTP2 across calls; network/timeout errors are retryable; MLLP TLS handshakes are timeout-bounded; staged FTP/SFTP uploads are hidden from pollers; conformance `R` usage requires content; self-closing profile segments keep siblings; XML element numbers are capped; `DateShift` is multibyte-safe; Safe Harbor covers DG1/STF/PRD/TXA identifiers; WASM validates against the MSH-9 schema and generates MSH-10/11; testpanel caps HTTP bodies and locks the unimplemented SFTP server
- Third review round (36 minors): saturating substring and char-correct capped pad; validator skips component key 0; codegen sanitizes doc comments and maps components of optional fields to `Option`; dead parser flags wired up (`preserve_invalid_escapes`, `validate_segment_ids` with a known-ID table); truncation warnings emitted (new `SegmentsTruncated` code); derive checks MSH-9, fails missing required fields, rejects duplicate mappings, and round-trips escapes; datetime accepts reduced precision and rejects trailing garbage; partial option-tuples preserved; z_segment enforces IDs and segment match; dead `__z_segment_*` helpers removed; terser paths reject garbage, queries search whole fields, iterators document skipping, QAK counts are unknown-not-zero, `set` gap-fill capped; templates gain literal-variable mode, position caps, and sticky inheritance flags; API-key compare leaks nothing; logging/metrics gain `try_init`; host-key pins surface `HostKey`; queue IDs reject traversal; empty HMAC keys rejected; poller tracks mtime stability and reports skips; filesystem temp handling fixed; MemTransport reports mtimes; XML element names sanitized; mapping indexes and predicate depth capped; WASM validates MSH inputs; testpanel caps MLLP frames and download sizes
- Fourth review round (15 majors): codegen sanitizes attribute strings and struct names; transform rules keep private params; control IDs gain counter+pid uniqueness; `hl7_type` fails missing required components; pool evictions close gracefully (`test_on_acquire` removed as unimplementable without I/O probes; permit-leak claim disproven); HTTP builders preserve timeouts; TLS handshake/connection timeouts; WebSocket broadcast implemented; conformance X-usage requires content; ServiceRequest maps coding systems; Redactor Debug redacts the HMAC key; WASM `version()` returns dotted form; testpanel truncation is char-safe and tree repetition paths are 1-based
- Fourth review round (44 minors): strict streaming segment IDs; NM grammar check; honest composite-validation docs; out-of-schema segments warn in all modes (schemas are minimal); `ValidationContext::default` is strict; timestamps reject offsets and fold fractions; atomic in-place transforms; BLC replaced with BLG plus a schema-crosschecked ID table; `Vec` tuples error on partials; `SerializeSegmentField` propagates errors; inheritance depth capped; FHIR deceased-choice, ORC-9 fallback, calendar dates, and redacted errors; capped webhook backoff; media-type and scheme auth fixes; WS timeouts; TLS error context; explicit body-limit knob; XML digit IDs; truncated-profile and bad-Length errors; symlink/absolute-path hardening; normalized FTP paths; narrowed MLSD fallback; mtime-aware stability; all-fail quarantine; per-poll byte budget; MSH-18 intake decoding; collision-proof queue IDs; checked date shifts; sanitized test-server ACKs; loopback FTP defaults; XSS-free example; bounded test reads; raw MSH JSON; delimiter-aware CLI display; WASM point releases; CI feature matrix; workspace quick-xml pin; explicit readme keys and docs.rs links (router ACK-drop and same-second redrop claims disproven/documented)
- Fifth review round (6 majors): Safe Harbor extended to 75 more rules across GT1/IN1/NK1/PV1/PD1/ORC/EVN/OBR/TXA/IN2/IN3/SCH/ROL/PR1/CTD/RXD/RXE/FT1/BLG/ACC/PDA with documented 34-segment coverage; refused medication maps to `not-done`; all FHIR converters validate calendar datetimes via shared helpers; `is_acknowledgment` recognizes bare MSH-9 ACKs; datetime errors redacted across converters and mappings
- Fifth review round (32 minors): capped mapping target depth; uncapped FHIR names/ids/addresses with empty-gap skipping; repeat-emitting reverse patient writers; empty-is-absent guards (RXA-9, SPM-20, ORC-2/3/4, AL1-2/3/4, absent PV1 doctors); round-trip-safe reverse observation (D status, DTM type, text-only ranges); per-OBR DiagnosticReport linking; ORC-paired TQ1 priority; preserved zones, minutes, and YYYY-MM precision across converters and mappings; Practitioner id into PV1-7; XTN email telecoms; strict composite rejection in custom scalar/tuple/`Vec` parses; fraction-preserving datetime serialization; single-pass template substitution; absent MSH-9 fails template checks; partial MSH-9 agreement and whole/component overlap rejection in derives; MSH-1/2 template rejection; `get_if` surfaces malformed paths; hygienic `z_segment!` paste; char-counted length checks; exact client media-type gate; JWT behavior tests; doc-attachment repairs; corrected WASM perf claim; strict `MemTransport` paths; queue temp-file reaping; `route_all` fallback tests
- Sixth review round (5 blockers, 30 majors, 24 minors): streaming parser preserves empty fields; MLLP delivers pipelined frames via per-connection leftover buffer; Safe Harbor covers OBR-32..35/OBX-25/PID-12 plus audited IN1/IN2/SCH name fields; unique FTP/SFTP staging names; repeating/optional derive failures propagate; required-`Vec` derive support with codegen emission; uncapped-FHIR-style datetime/zone/precision completion (observation, encounter, medication, procedure); vaccine/coding-system mapping; PRB display+system; PV1-3 location detail; empty-is-absent across condition/medication/procedure/immunization/service-request/specimen extractors; reverse telecom/name/datetime fixes; TM validation; dose-error redaction; mapping non-string and default-interpolation errors; XPN-6 degree; text-only allergy codes; conformance MSH-1/2 and RE fixes; ACK trigger normalization; unparsable MSH-12 rejection; char-counted validator lengths; lenient encoding padding; all-repetition field checks; ASCII ID validation; rule-severity honesty; batch separator/totals fixes; MSH placeholder docs; bare-MSH-9 agreement; partial-tuple acceptance; whole-composite template lengths; registry doc fixes; required Segment `id`; plain-HTTP request timeout; mTLS negative test; archive versioning; atomic dequeue claims; saturating queue math; garbled-trailer errors; orphan-body reaping; strict XML duplicate rejection; WASM full-value extracts, segment search fallback, version guard, `@throws` docs, corrected perf claims; bracket-aware CLI SNI; full CI feature matrix; CLI parse/convert/info e2e tests
- Seventh review round (2 blockers, 21 majors, 35 minors): file-queue at-least-once (body-before-meta, lock-held mutating paths, runtime skip of partial entries); WASM JS clock for MSH-7/control-ID (node-verified); shared FHIR coding-system table; RXA-21 Action-Code unmapped; DG1/PRB/RXA-5 system mapping; immunization/specimen empty sweeps; reverse XPN-6/XCN-7/PL round-trips; validator cardinality enforcement with DG1 schema-flag corrections; second-MSH alignment; capped PHI in errors; streaming trailing-delimiter and bare-MSH parity; conformance message delimiters; unsplit-MSH-9 tolerance; documented first-component Terser contract; `hl7_type` attribute/generic preservation; engine MSH placeholders; subcomponent-aware derive round-trips; cause-specific TryFrom errors; empty-segment-id and delimiter-field set rejection; subcomponent-counted template lengths; mock HTTP parity layers and knobs; auth-before-content-type; pool wait honesty; outbound MLLP size checks; XML media-type gate removal; truncation-specific EOF errors; mock AE NACK on handler errors; suffixed XML message roots; transform minute-precision datetimes; uniform queue skip format; self-settling poller rejection; JSON-compatible WASM serialization with string keys and nulls; CI and `--charset` living-doc updates (valueBoolean non-round-trip documented: ST+Y is indistinguishable from string "Y")
- Eighth review round (5 blockers, 10 majors, 45 minors): Safe Harbor identifier/telecom/date sweeps (schema-verified IN1/IN2/GT1/NK1/SCH/ORC/OBR/OBX/DG1/ROL/PR1/FT1/RXD/RXE/CTD/EVN/ACC/PD1/PV1 rules), PD1-19 un-removed, structure-safe DR handling; XAD other-designation lines; FHIR `HH:MM:SS` times; RXR-2 body-site pairing; text-only CE values; shared-system allergy codes; reverse birth-order, stable system names, XCN-10 maiden/temp; literal unsplit-value semantics with `from_delimited` docs; SI nonnegative; PT/Table-0103 agreement; empty-aware conformance cardinality; programmatic-only Usage C; leading-blank and explicit-empty-MSH-3 parse parity; codepoint-only charset errors; truncated NA echoes; tolerant partial `Vec`-tuples; escape-aware derive component/`hl7_type` round-trips; empty-String absence; all-repetition terser filter; literal-`&` set docs; codegen MSH-1/2 skip and key fallback; required-`Vec` runtime pins; RFC 9110 `WWW-Authenticate` challenges; empty-CA rejection; slow-handshake-tolerant mock accept; NLST directory probing; tolerant SFTP mkdir; locked queue stats; trailing-empty and dotted-root XML round-trips; strict transform pad/date tails; shippable WASM types with async-init docs; source-build install docs; segments-first search; full testpanel version list; mllp `full` CI row (C4 unified under the shared coding table as `urn:oid:C4`)
- Ninth review round (4 blockers, 17 majors, 28 minors): text-only OBX-5/CE round-trips; stable reverse system names; text-only Condition/Procedure/ServiceRequest/Medication concepts; JWT `nbf` enforcement; all-repetition BTS totals; ORC-before-OBR codegen order; `--tls` refused on plain HTTP; SFTP empty-root listing; parent/order identifier redaction (ORC-8, OBR-26/29, PRB-4/5), STF DLN/date coverage, TQ datetime components, wrong-date-rule removals (PRB-24/25, IN1-14/15); allergy YAML system parity; given-only practitioner names; discharge-finished encounters; RXA-3/vaccine-code absence errors; YYYYMM fallback completion; mapping fraction parity; strict BTS/FTS numerics; decoded repeating lengths with documented first-component rule for coded fields; unterminated-escape errors; decoded conformance lengths; empty-input streaming errors; eager client URL validation with diagnostic bodies; TLS Nagle parity; pool min/max honesty; bulk case/empty-ID handling; whitespace-ID rejection; template autofill/required/placeholder rules; `hl7_type`/segment-model duplicate and `required` rejections; struct-name collision suffixes; invalid-present runtime pins; documented `Vec<String>`/schema trust models; lenient XML mismatch skips; settle-failure pins; `--server-name` guard (whole-value non-repeating length rejected: incompatible with real coded-field text; SPM-17 already range-aware)
- Eleventh review round (second blocker-free: 18 majors, 25 minors): shared procedure coding fallback; encounter status honors undischarged classes (empty class unknown); text-only OBR-4/RXA-5/SPM-4 preserved as text; reverse datetimes keep negative-offset signs; reverse CVX/NDC/MVX arms; reverse usual/unknown map to XCN-10 U; reverse name/address overflow space-joined; anchored HTTP retry verdicts; quarantined queue entries surface in dead_letters; JWT array audiences accepted; wire-faithful Safe Harbor hashing plus IN1-7 removal; per-pair hex-escape decoding; pre-mutation zero-index rejection in TerserMut; position-keeping derive reads; untrimmed field lengths; streaming post-header separator parity; XCN display builders (OBX-16, ORC-12, RXA-10); display-only participants; empty type-code filters; PV1/ORC repetition sweeps; convert presence via whole-field emptiness; codegen dedupe and SIU RGS/AIS-group order; case-insensitive HTTP routing and schemes; empty-rename rejection; standalone BroadcastChannel docs; strict foreign-prefix XML rejection; required-scalar completeness docs; position-based testpanel backfill; transform format docs; unsigned parse_date; truncated from_iana echoes; strict Z-segment ids
- Tenth review round (first blocker-free: 10 majors, 22 minors): MSH-9-3/CX-5 optional in all 129 schemas with a documented installed-base deviation; shared observation coding table; ServiceRequest order-group pairing and OBR-31-3 reason systems; lenient invalid-PID-29 drops with field-attributed datetime errors; Encounter participant displays include given names; XCN-10 name-type mapping; RXR-1 dosage routes; per-bound SPM-17 leniency; DG1-backed Condition mapping with a narrowed single-coded-PRB doc claim; JWT `exp` pinned required; MLLP stale-buffered-frame sends refused; HTTP/1-only TLS docs; FHS/BHS delimiter guards across derive/templates with built-header placeholders; `TerserMut` creation-path segment-ID validation; HAPI-verified PRD Safe Harbor audit; strict substring lengths; empty XML field elements; FHS/BHS-13 slot preservation; MSH/FHS/BHS post-header separator errors; bad header datetimes error; NM-grammar BTS totals; ASCII-only delimiters on both parse paths; long-value truncation in segment/version/charset/trailer echoes; Table 0104 gains 2.8.2; CI runs the wasm-pack browser suite
- Twelfth review round (1 blocker, 19 majors, 24 minors): SFTP empty-path rejection before I/O; unique restarted-OBX observation ids; OBR-3 filler identifiers; RXA-20 `NA` maps to `not-done`; shared 0396 short-form coding arms; unset practitioner `name.use`; explicit component-3 systems honored over bound-table defaults; text-only OBX-3 preserved; reverse U-name/omitted-address round-trips; interpretation display round-trips; lossless same-version conversion of local fields; interleaved WebSocket control frames; testpanel trigger restamp and dropped-field stamping; first-repetition CLI display; unsigned custom date/time parses; composite RCP fields; deterministic validator ordering; validated header datetimes; UCUM quantity systems; compilable codegen idents; deterministic codegen keys; uppercase conformance ids/paths; unescaped profile entities; documented reverse first-only writes; absolute SFTP roots; lone-file poller guarantee; honest quarantine labels; clamped broadcast capacity; documented mock panics; case-insensitive CLI schemes; documented transform expansions/defaults/errors; strict template placeholders; accurate segment-id errors; sorted registry ids; required QAK-1
- Thirteenth review round (blocker-free: 16 majors, 22 minors): procedure I10 falls through to shared icd-10 table; IG ConceptMap OBR-25/OBX-11 status arms (partial/registered/amended/entered-in-error); shared-table RXA-9/RXA-18 systems with displays; verbatim reverse practitioner authorities; XTN-2/XTN-3 telecom round-trips; bounded WebSocket connects; filesystem-root SFTP root; custom-delimiter XML round-trips; DNS-resolving SFTP dials; MSH-18-aware File>Save; fractional header datetimes with emission; double-sign offset rejection (parser + custom); escaping composite builders; every-occurrence builtin rules; OBR-31/OBX-8 repetition loops; collision-proof observation ids; text-only medication codes; sorted convert reports; lowest-number duplicate targets; collision-suffixed message structs; nonzero predicate indexes; verbatim non-Location refs; saturating capped retry waits; cleared default handlers; documented no-flush-on-drop; tracing for library logs; documented default/skip wiring; literal template defaults; empty MSH-9/10/12 errors; loopback test servers; logged undecodable frames; case-insensitive testpanel schemes; live tree-path branch; documented first-subcomponent reads; qualified derive wrappers
- ORU FHIR bundles now include the Patient resource when PID is present
- Terser field-0 paths (`PID-0`) are malformed (`Err`) on reads and writes instead of a silent `None` on reads
- `Delimiters::validate` rejects non-ASCII separators, which corrupt byte-offset MSH-1/MSH-2 framing
- Streaming parser no longer hard-errors on invalid escapes when `preserve_invalid_escapes` is set (warns like the batch parser)
- `query_response` example builds composite fields with `from_delimited` (was emitting `\S\` escapes)
- CLI strips trailing paths from `mllp://` send targets; `info` average guards empty messages; `convert` failures use `bail!`
- FHIR `convert_oru` example now converts OBR DiagnosticReports; `convert_adt` shows bundle conversion and dropped segments
- Docs: `integration.md` CLI section lists all 7 commands with `diff` flags and the `fhir` feature gate; schemas README catalog regenerated (47 keys, 310 files with per-version availability); CONVERTERS.md discloses lossy status/gender/class/type defaults; `performance.md` lists all 13 bench targets; SBOM README clarifies 22 crates + facade; WASM README/d.ts cover the new validation API and Firefox/geckodriver test prereq
- Supply chain: replaced unmaintained `serde_yaml`/`unsafe-libyaml` with `serde-saphyr` (RUSTSEC-2024-0449); updated `rustls` 0.23.45 → 0.23.46 (RUSTSEC-2026-0346–0349)
- `generate_control_id` no longer panics on pre-1970 system clocks (falls back to zero; uniqueness still holds via counter+PID)
- testpanel `build.rs` renders the ICO to `OUT_DIR` instead of the source tree (source writes fail `cargo publish` verification)

### Changed

- **Breaking**: `Bundle::add_resource`/`BundleBuilder::add_resource` return `ConversionResult`; `ConvertError` gains a `Schema` variant (loses `PartialEq`/`Eq`); unparseable FHIR numeric/datetime values now error instead of being silently dropped
- MSRV is now Rust 1.91 (`rust-version` in every manifest)
- MSRV raised to Rust 1.99 (`rust-version` in every manifest)
- **Breaking**: `Terser::get("PID-0")` returns `Err` (was `Ok(None)`); component/subcomponent 0 still reads `None`
- **Breaking**: `Delimiters::from_encoding_characters`/`validate` reject non-ASCII separators (previously accepted when unique)
- ORU `--to fhir` CLI output now includes the Patient resource when PID is present
- templates/transform `Error` gains a `YamlSer` variant (serde-saphyr splits serialize/deserialize errors); template structs gain `PartialEq`

## [0.8.0] - 2026-10-13

### Added

- Living SDLC documentation: requirements specification (`docs/requirements.md`), design specification (`docs/design.md`), integration guide (`docs/integration.md` with executed snippets), CycloneDX SBOM (`docs/sbom/`), and a documentation index with update rules (`docs/README.md`)
- `scripts/merge_sbom.py` merges per-crate CycloneDX files into one workspace SBOM
- Declarative FHIR mappings gain a `fallback_source` rule key (second Terser path tried when `source` resolves nothing); the shipped allergy table uses it for `code.text`

### Changed

- **Breaking**: server-side `with_auth` (`HttpServer`, `MockHttpServer`) now requires the `auth` feature; without it the method does not exist (previously every authenticated request failed with 500 at runtime)
- **Breaking**: `FieldProfile` gains an `item_no` field preserving the HL7 item number (update struct literals)
- Measured performance figures replace estimates: cached Terser ~60ns (~1.4x), small ADT ~60k msg/s, medium ORU ~19k msg/s

### Fixed

- Documentation staleness: 23-crate workspace map (was 10), 12+4 FHIR converters (was 9), ADT A34, full v2.1–v2.8.2 version list, BAR/MFN builder coverage, and a broken `with_strict_mode` blog snippet now using `ValidationContext`
- FHIR converters used 0-based Terser paths: displays now read component 2, coding systems component 3, repetitions/segments 1-based (patient identifiers/authority/type, medication, procedure, diagnostic report, condition, specimen, service request, immunization, encounter, allergy with description/system reads)
- `BulkTerser` repetition wildcards (`PID-5(*)-1`) always errored; `(*)` is now parsed and expanded 1-based
- WASM `extractPatientDemographics`/`extractObservations` indexing: family/given names, per-segment reads, and test names
- `MockHttpServer::with_tls` was silently ignored; the mock now serves real HTTPS with `https://` URLs (new `serve_tls_on`)
- Conformance profile `ItemNo` misused as field position; position is now the 1-based element ordinal
- `RetryConfig::new(0, _)` panicked; attempts clamp to a minimum of 1
- Test panel XML tab missing from the tab bar (`ActiveTab::all()`)
- SRS/SDS/guide corrections (converter count, derive names, `HttpClient::with_tls`, echo-by-design transports), README rules snippet/throughput/crate map, blog WASM/TLS/perf claims, crate READMEs, RFC 0001 deviations, and `TERSER_INDEXING.md` rewritten to 1-based truth

## [0.7.0] - 2026-10-13

### Added

- BAR builders: `BarP01Builder` (add patient accounts: demographics, visit, account, diagnoses, procedures, guarantor, insurance) and delegating `BarP02Builder` (purge)
- MFN builder: `MfnM01Builder` with schema-valid master-file defaults plus `add_segment` payload passthrough for record data
- Conformance coverage for BAR_P01, BAR_P02, MFN_M01 (56 tests total)

### Fixed

- Table 0292 (CVX) gains verified code 141 (CDC IIS: Influenza, split virus, trivalent, preservative, Active); snapshot ceiling (01-122, 141, 998-999) now documented at the source
- ORU OBX-5 takes the shape of OBX-2: coded/composite value types split delimiters into structure, `ST`/`TX`/`FT` stay literal so text escapes correctly
- Last pre-existing clippy warnings removed workspace-wide (`table_iso4217` rename, mllp test-server `while let`, redundant borrows)

## [0.6.0] - 2026-10-13

### Changed

- Strict validation is now the default spec-compliance posture: all `Validator` constructors use `ValidationContext::strict()`, so MSH-12 version drift fails instead of warning. `standard()` (drift warns) and `lenient()` remain explicit opt-outs
- `vynahl7 validate` defaults to strict; `--strict` restates it, new `--standard` flag covers the middle ground, `--lenient` unchanged. JSON output gains a `mode` field and text output prints the validation mode
- Testpanel Validator tab validates strict with an explicit compliance label

### Added

- `TableRegistry::get_table_mut` for extending standard code tables with site-local codes (e.g. NDC alongside CVX in 0292) without replacing them; documented with a worked example plus `tests/site_tables.rs` proving strict rejects unregistered codes and accepts extended ones

## [0.5.1] - 2026-10-13

### Fixed

- Builder wire corruption: composite values passed through `Field::from_value` were stored as a single component and escape-encoded on output (`PID-5` built from `Smith`/`John` encoded as `Smith\S\John`). Builders now split composites into real structure, so built messages encode with literal delimiters and Terser paths resolve on built messages
- `vynahl7 validate` and the testpanel Validator tab now auto-select the message schema from MSH-9, falling back to structural validation with an explicit note when no schema exists (QBP/RSP/batch)
- Testpanel enriched samples corrected to schema truth (17/17 pass strict validation): RDE recast as a CVX-coded influenza vaccine order (v2.5 tables RXE-2 to 0292 in every version), PR1-3 procedure-method code `C4`, DRG/DG1 coding-system cleanup, TXA-17/18 remap, case-sensitive vocabulary fixes
- Conformance test data corrected where proper structure exposed real values: FT1-7 coding system `CPT` is not a table 0396 code, now `C4`

### Added

- `Field::from_delimited` constructor (splits `~`/`^`/`&` into structure) plus `set_delimited_field` builder helpers; `from_value` documented as literal-only
- CLI `validate --format json` gains a `schema_applied` flag and fallback note
- Conformance suite: wire-escape regression check inside `assert_conformant` plus 7 composite-structure tests (53 total)

## [0.5.0] - 2026-10-13

### Fixed

- Validator no longer reports required components for empty repetitions: an empty field means absent in HL7, so parsed messages (which materialize empty wire positions) validate like sparse-built ones
- Field-level table checks are skipped when the schema assigns the same table to a component other than 1 (e.g. XPN name-type table 0200 on component 7); the component-level checks own those
- Field-level tables on CQ quantity/units fields are checked against the units (component 2) instead of the numeric quantity, so textbook values like QRD-7 `10^RD` validate
- `DFT` builders wire `transaction_code`/`transaction_amount` into FT1 (previously dropped by `build()`); `MDM` builders wire `unique_document_number` into TXA-12
- ADT/DFT/MDM delegates emit their own trigger in EVN-1 (shared shapes hardcoded the first trigger, e.g. A02 messages carried EVN-1 `A01`)

### Added

- Builder conformance suite (`vyna-hl7-validator/tests/builder_conformance.rs`, 46 tests): every message builder with a schema validates clean at v2.5 as built and after a strict parse round-trip
- New builder setters for schema-required content: ADT `patient_class` forwarding (A04/A08/A11/A12/A13/A17/A28/A31), DFT `transaction_date`/`transaction_type`, ORU `universal_service_id`, OUL `result_status`, QRY `quantity_limited_request`/`who_subject_filter`/`what_department_data_code`, MDM `patient_class`/`document_completion_status`/`observation_identifier`/`observation_value`/`result_status`, SIU `event_reason`/`filler_contact`/`entered_by`/`resource_action_code`, ACK `trigger_event` (auto-filled by `for_message`, so MSH-9 reads `ACK^A01`), RDE `give_amount_minimum`/`give_units`/`route`, RAS `administered_code`/`amount`/`datetime_start`/`datetime_end`/`route`, RDS `dispense_code`/`datetime_dispensed`/`dispense_amount`/`prescription_number`/`route`, RGV `give_amount_minimum`/`give_units`/`route`, RRA/RRD `ack_code`/`acknowledged_control_id`
- Builders now emit previously missing required segments: RGS (SIU), PV1 (MDM), OBX (MDM T02/T04), RXR/TQ1 (RDE/RGV), MSA (RRA/RRD)

### Changed

- **Breaking:** pharmacy builders emit their own message shapes instead of reusing the RDE shape: RAS emits RXA+RXR, RDS emits RXD+RXR, RGV emits RXG+RXR+TQ1, RRA/RRD emit MSA (+PID when fully identified). `RasO17Builder::give_code` is now `administered_code`, `RdsO13Builder::give_code` is now `dispense_code`, and `RraO18Builder`/`RrdO14Builder` lose `order_control`/`placer_order_number`/`give_code` (replaced by `ack_code`/`acknowledged_control_id`)

## [0.4.0] - 2026-10-13

### Removed

- DICOM support removed from the test panel (SCU/SCP tab, `dicom-*` dependencies) to keep the project HL7-only
- 22 validation schemas for message structures that do not exist in their version (10 pre-dating v2.3 pharmacy/laboratory triggers and DFT^P11; QRY/ORM/MFN^M01/OUL^R21 withdrawn from v2.7/v2.8 in favor of QBP/OMG/MFN^M04/OUL^R22); `list_available_schemas` is now version-accurate

### Fixed

- Validation schemas re-skinned against the HAPI structure database (segments) and hl7apy (fields/components), arbitrated where the oracles disagree: ~7.9k datatype corrections (v2.3 CM_* composites, IS/CWE migrations, TS/DTM), segment sets/flags aligned with HAPI, ~1.6k table backfills, bogus table codes dropped, `CON_` renamed to the real `CON` segment ID
- Vocabulary registry regenerated: 265 enforced tables (was 196), 28 site-defined tables documented, ISO 4217 currency codes added, hl7apy `9999` unknown-table sentinel purged from schemas

## [0.3.0] - 2026-10-12

### Fixed

- MSH-9.3 (Message Structure) is now optional in all schemas: real wires carry 2 MSH-9 components, and the library's own builders emit 2
- `AdtA40Builder` emits EVN-1 `A40` (was `A01`), the required PV1 segment, and the MRG segment with repeatable prior IDs/names

### Added

- WASM bindings accept HL7 versions 2.1 and 2.2

### Changed

- Dependencies updated to latest (`hmac` 0.13, `sha2` 0.11, `russh` 0.64)

## [0.2.0] - 2026-10-12

### Added

- Typed codegen model: schema-driven HAPI-style message structs
- Message coverage: VXU_V04 immunization, PPR_PC1 problems, OMP_O09 pharmacy orders, ADT_A34 merges (schemas, builders, validation)
- FHIR: declarative YAML mapping plus Bundle output
- New crates: Safe Harbor PHI redaction, durable store-and-forward queue, batch file exchange with FTP/SFTP transports, schema-driven cross-version conversion
- Serde `Serialize`/`Deserialize` derives for the core model
- Vocabulary: 183-table registry with code patterns and component-level table checks
- CLI: `send` (MLLP/HTTP) and `diff` commands plus a core message diff engine
- Typed HL7 timestamps with precision and UTC offsets
- Validation contexts: strict/standard/lenient severity profiles (`--strict`/`--lenient` CLI flags)
- Streaming MLLP codec (`tokio_util` `Decoder`/`Encoder`, `Framed` support)
- HL7 v2.1 (23 messages) and v2.2 (27 messages) validation schemas; legacy `PN/AD/TN/CN/CK/RI/CM` datatypes

### Fixed

- ID datatype rule rejected dotted values (false MSH-12 errors on 2.2/2.5+)

## [0.1.0] - 2026-10-12

### Changed

- Initial VynaHL7 release (Vyna Healthcare product family library), forked from rs7 1.6.1 with versioning restarted at 0.1.0
- Renamed project from rs7 to VynaHL7: all crates renamed from `rs7-*` to `vyna-hl7-*`, Rust paths from `rs7_*` to `vyna_hl7_*`, CLI binary to `vynahl7`, and documentation updated accordingly

[Unreleased]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.11.0...HEAD
[0.11.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.9.1...v0.10.0
[0.9.1]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.5.1...v0.6.0
[0.5.1]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/FlostelInfoTech/vynahl7/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/FlostelInfoTech/vynahl7/releases/tag/v0.1.0
