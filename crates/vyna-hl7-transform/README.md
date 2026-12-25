# vyna-hl7-transform

Message transformation framework for HL7 v2.x messages.

## Overview

Transform HL7 messages using field mappings, transformation functions, and declarative configuration.

## Features

- Field-to-field mappings
- 15 built-in transformation functions (uppercase, lowercase, trim, date formatting, etc.)
- Custom transformation functions
- YAML/JSON configuration support
- Context data for parameterized transforms

## Installation

```toml
[dependencies]
vyna-hl7-transform = "0.13"
```

## Quick Example

```rust
use vyna_hl7_transform::MessageTransformer;
use vyna_hl7_transform::transforms::{lowercase, uppercase};

let mut transformer = MessageTransformer::new();
transformer.add_mapping("PID-3", "PID-3"); // Copy the identifier
transformer.add_transform("PID-5-1", "PID-5-1", uppercase); // Family name
transformer.add_transform("PID-13-4", "PID-13-4", lowercase); // E-mail address

let transformed = transformer.transform(&message)?;
```

See [main README](../../README.md) for full documentation.

## License

Copyright (c) 2024-2026 Alex SHAO Fan.

Licensed under the MIT License — see the [LICENSE](../../LICENSE) file.
