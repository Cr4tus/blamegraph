//! Folded stacks (`a;b;c 42`) and the per-function counts derived from them.

use std::collections::{BTreeMap, BTreeSet};

use crate::Error;

/// A profile as folded stacks: root-first frames joined by `;`, mapped to a sample weight.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folded {
    stacks: BTreeMap<String, u64>,
}

impl Folded {
    /// Creates an empty profile.
    pub fn new() -> Self {
        Self::default()
    }

    /// Parses the folded format. Blank lines and lines starting with `#` are skipped.
    ///
    /// Each other line must end with an unsigned integer weight separated by whitespace.
    ///
    /// # Errors
    /// Returns [`Error::Parse`] with the 1-based line number for a malformed line.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let mut out = Self::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim_end();
            // A comment is decided after trimming the start as well: a stack that began with
            // `#` after leading whitespace would otherwise be written back as a comment.
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (stack, weight) =
                line.rsplit_once(char::is_whitespace)
                    .ok_or_else(|| Error::Parse {
                        line: i + 1,
                        message: "expected `stack weight`".into(),
                    })?;
            let weight: u64 = weight.parse().map_err(|_| Error::Parse {
                line: i + 1,
                message: format!("weight `{weight}` is not an unsigned integer"),
            })?;
            let stack = stack.trim();
            if stack.is_empty() {
                return Err(Error::Parse {
                    line: i + 1,
                    message: "empty stack".into(),
                });
            }
            out.add(stack, weight);
        }
        Ok(out)
    }

    /// Adds `weight` to a stack.
    pub fn add(&mut self, stack: &str, weight: u64) {
        let slot = self.stacks.entry(stack.to_owned()).or_insert(0);
        *slot = slot.saturating_add(weight);
    }

    /// Iterates over `(stack, weight)` in stack order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u64)> {
        self.stacks.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// Sum of all weights.
    pub fn total(&self) -> u64 {
        self.stacks.values().fold(0u64, |a, &w| a.saturating_add(w))
    }

    /// Whether the profile has no samples.
    pub fn is_empty(&self) -> bool {
        self.stacks.values().all(|&w| w == 0)
    }

    /// Weight where each function is the innermost (last) frame.
    pub fn self_counts(&self) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        for (stack, w) in &self.stacks {
            let leaf = stack.rsplit(';').next().unwrap_or(stack);
            let slot = out.entry(leaf.to_owned()).or_insert(0u64);
            *slot = slot.saturating_add(*w);
        }
        out
    }

    /// Weight of every stack a function appears in, counting a stack once per function even
    /// when the function recurses.
    pub fn inclusive_counts(&self) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        for (stack, w) in &self.stacks {
            let uniq: BTreeSet<&str> = stack.split(';').collect();
            for f in uniq {
                let slot = out.entry(f.to_owned()).or_insert(0u64);
                *slot = slot.saturating_add(*w);
            }
        }
        out
    }

    /// Serialises to the folded format, one stack per line.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        for (stack, w) in &self.stacks {
            s.push_str(stack);
            s.push(' ');
            s.push_str(&w.to_string());
            s.push('\n');
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_indented_hash_line_is_a_comment_so_the_round_trip_holds() {
        // Found by the `folded` fuzz target: "  #a 1" parsed as the stack `#a`, whose text form
        // `#a 1` is a comment, so parsing the output gave a different profile.
        let f = Folded::parse("  #a 1\nmain 2\n").unwrap();
        assert_eq!(f.total(), 2);
        assert_eq!(Folded::parse(&f.to_text()).unwrap(), f);
    }

    #[test]
    fn parses_and_aggregates() {
        let f = Folded::parse("main;a;b 3\nmain;a 2\n# c\n\nmain;a;b 1\n").unwrap();
        assert_eq!(f.total(), 6);
        assert_eq!(f.self_counts()["b"], 4);
        assert_eq!(f.self_counts()["a"], 2);
        assert_eq!(f.inclusive_counts()["a"], 6);
        assert_eq!(f.inclusive_counts()["main"], 6);
    }

    #[test]
    fn recursion_counted_once_inclusively() {
        let f = Folded::parse("r;r;r;x 5\n").unwrap();
        assert_eq!(f.inclusive_counts()["r"], 5);
    }

    #[test]
    fn frames_may_contain_spaces() {
        let f = Folded::parse("main;foo bar::baz(int) 7\n").unwrap();
        assert_eq!(f.self_counts()["foo bar::baz(int)"], 7);
    }

    #[test]
    fn rejects_malformed_lines() {
        assert!(matches!(
            Folded::parse("a;b\n"),
            Err(Error::Parse { line: 1, .. })
        ));
        assert!(matches!(
            Folded::parse("ok 1\nbad x\n"),
            Err(Error::Parse { line: 2, .. })
        ));
        assert!(Folded::parse("a -1\n").is_err());
        assert!(Folded::parse(" 5\n").is_err());
    }

    #[test]
    fn empty_input_is_empty_profile() {
        let f = Folded::parse("").unwrap();
        assert!(f.is_empty());
        assert_eq!(f.total(), 0);
    }

    #[test]
    fn huge_weights_saturate_instead_of_overflowing() {
        let max = u64::MAX;
        let f = Folded::parse(&format!("a;b {max}\na;b {max}\na;c {max}\n")).unwrap();
        assert_eq!(f.total(), u64::MAX);
        assert_eq!(f.self_counts()["b"], u64::MAX);
        assert_eq!(f.inclusive_counts()["a"], u64::MAX);
    }

    #[test]
    fn round_trips() {
        let f = Folded::parse("a;b 3\nc 4\n").unwrap();
        assert_eq!(Folded::parse(&f.to_text()).unwrap(), f);
    }
}
