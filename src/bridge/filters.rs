//! Message filters (Discord.scala `shouldFilter`): Java `String.matches`, so whole-text matches.

use std::collections::HashMap;

use fancy_regex::Regex;
use tracing::error;

use crate::config::FiltersConfig;

pub struct Filters {
    global: Option<FiltersConfig>,
    compiled: HashMap<Vec<String>, Vec<Regex>>,
}

fn compile(patterns: &[String]) -> Vec<Regex> {
    patterns
        .iter()
        .filter_map(|p| match Regex::new(&format!("^(?:{p})$")) {
            Ok(r) => Some(r),
            Err(e) => {
                error!("Filter pattern {p:?} is invalid and is skipped: {e}");
                None
            }
        })
        .collect()
}

impl Filters {
    /// Compiles the global filters and every channel's own filters once, at start.
    pub fn new<'a>(
        global: Option<&'a FiltersConfig>,
        locals: impl IntoIterator<Item = &'a FiltersConfig>,
    ) -> Self {
        let mut compiled = HashMap::new();
        for f in global.into_iter().chain(locals) {
            compiled
                .entry(f.patterns.clone())
                .or_insert_with(|| compile(&f.patterns));
        }
        Self {
            global: global.cloned(),
            compiled,
        }
    }

    /// A channel's own filters replace the global ones.
    #[must_use]
    pub fn matches(&self, local: Option<&FiltersConfig>, text: &str) -> bool {
        let Some(f) = local.or(self.global.as_ref()).filter(|f| f.enabled) else {
            return false;
        };
        let late;
        let regexes = if let Some(r) = self.compiled.get(&f.patterns) {
            r
        } else {
            late = compile(&f.patterns);
            &late
        };
        regexes.iter().any(|r| r.is_match(text).unwrap_or(false))
    }
}
