pub mod error;
pub mod hw;
pub mod image;
pub mod job;
pub mod text;
pub mod writer;

use unimac_core::{report::Report, rules::{RuleSet, Verdict}};

/// Same engine and same rule files as the loader.
pub fn evaluate(r: &Report) -> Verdict {
    RuleSet::parse(writer::RULES.iter().map(|f| f.1)).expect("embedded rules are tested").evaluate(r)
}
