//! Interface strings from `locales/`.
use std::{collections::BTreeMap, sync::LazyLock};

static EN: LazyLock<BTreeMap<String, String>> =
    LazyLock::new(|| toml::from_str(include_str!("../locales/en.toml")).expect("locales/en.toml is valid"));

pub fn t(key: &str) -> &'static str {
    EN.get(key).unwrap_or_else(|| panic!("missing interface string {key}"))
}

/// Replaces `{}` in the string.
pub fn tf(key: &str, value: impl std::fmt::Display) -> String {
    t(key).replace("{}", &value.to_string())
}
