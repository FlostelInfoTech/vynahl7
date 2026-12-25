//! Addresses a site gives to its own names.

use super::coding_systems::is_address;
use crate::error::{ConversionError, ConversionResult};
use std::collections::BTreeMap;
use std::sync::{PoisonError, RwLock};

/// Names and addresses, for the whole process.
pub(crate) struct SiteNames(RwLock<BTreeMap<String, String>>);

impl SiteNames {
    pub(crate) const fn new() -> Self {
        Self(RwLock::new(BTreeMap::new()))
    }

    pub(crate) fn register(&self, name: &str, address: &str) -> ConversionResult<()> {
        if name.is_empty() {
            return Err(ConversionError::Generic("the name is empty".to_string()));
        }
        if !is_address(address) {
            return Err(ConversionError::Generic(format!(
                "'{address}' is not an address: use http:, https: or urn:"
            )));
        }
        let mut names = self.0.write().unwrap_or_else(PoisonError::into_inner);
        names.insert(name.to_string(), address.to_string());
        Ok(())
    }

    pub(crate) fn address(&self, name: &str) -> Option<String> {
        let names = self.0.read().unwrap_or_else(PoisonError::into_inner);
        names.get(name).cloned()
    }

    pub(crate) fn name(&self, address: &str) -> Option<String> {
        let names = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let found = names.iter().find(|(_, known)| *known == address);
        found.map(|(name, _)| name.clone())
    }
}
