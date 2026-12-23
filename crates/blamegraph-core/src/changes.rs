//! Maps regressed functions to the files changed between base and head.
//!
//! This is a heuristic: a changed file is a candidate for a function when the diff text of
//! that file mentions the function's short name, or when the file name matches a segment of
//! the function's path.

use crate::analyze::Culprit;

/// One file from `git diff`, with its diff text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Path relative to the repository root.
    pub path: String,
    /// The unified diff of this file.
    pub diff: String,
}

/// Splits the output of `git diff` (any context size) into per-file diffs.
pub fn parse_unified_diff(text: &str) -> Vec<ChangedFile> {
    let mut out: Vec<ChangedFile> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            // `a/path b/path`; take the b/ side.
            let path = rest.rsplit_once(" b/").map_or(rest, |(_, p)| p).to_owned();
            out.push(ChangedFile {
                path,
                diff: String::new(),
            });
        } else if let Some(f) = out.last_mut() {
            f.diff.push_str(line);
            f.diff.push('\n');
        }
    }
    out
}

/// Short identifier of a (possibly demangled, generic) function name.
pub fn short_name(function: &str) -> &str {
    let no_args = function.split('(').next().unwrap_or(function).trim_end();
    // Walk back over a trailing `<...>` group and `::` separators to the last path segment.
    let mut depth = 0usize;
    let mut end = no_args.len();
    let mut start = 0usize;
    for (i, ch) in no_args.char_indices().rev() {
        match ch {
            '>' => {
                if depth == 0 && i + 1 == end {
                    end = i + 1;
                }
                depth += 1;
            }
            '<' => depth = depth.saturating_sub(1),
            ':' if depth == 0 && i + 1 < end => {
                start = i + 1;
                break;
            }
            _ => {}
        }
    }
    let seg = &no_args[start..end];
    seg.split('<').next().unwrap_or(seg).trim()
}

fn contains_word(haystack: &str, word: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    haystack.match_indices(word).any(|(i, _)| {
        let before = haystack[..i].chars().next_back();
        let after = haystack[i + word.len()..].chars().next();
        !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
    })
}

/// Fills `files` on each culprit with up to three likely changed files, best first.
pub fn attach_files(culprits: &mut [Culprit], changes: &[ChangedFile]) {
    for c in culprits {
        let short = short_name(&c.name);
        if short.len() < 3 {
            continue;
        }
        let mut scored: Vec<(u8, &str)> = changes
            .iter()
            .filter_map(|f| {
                let stem = f.path.rsplit('/').next()?.split('.').next()?;
                let in_diff = contains_word(&f.diff, short);
                let by_name = c.name.split("::").any(|seg| seg == stem) || short == stem;
                match (in_diff, by_name) {
                    (true, true) => Some((3, f.path.as_str())),
                    (true, false) => Some((2, f.path.as_str())),
                    (false, true) => Some((1, f.path.as_str())),
                    _ => None,
                }
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        c.files = scored
            .into_iter()
            .take(3)
            .map(|(_, p)| p.to_owned())
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MetricKind;

    fn culprit(name: &str) -> Culprit {
        Culprit {
            name: name.into(),
            kind: MetricKind::CpuSelf,
            shift: 1.0,
            share: 1.0,
            base_median: 1.0,
            head_median: 2.0,
            files: vec![],
            via: vec![],
        }
    }

    const DIFF: &str = "diff --git a/src/hot.rs b/src/hot.rs\n@@ -1 +1 @@\n-fn hot_loop() {}\n+fn hot_loop() { more(); }\ndiff --git a/README.md b/README.md\n@@ -1 +1 @@\n+text\n";

    #[test]
    fn splits_diff_by_file() {
        let f = parse_unified_diff(DIFF);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].path, "src/hot.rs");
        assert!(f[0].diff.contains("hot_loop"));
        assert!(parse_unified_diff("").is_empty());
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name("app::hot_loop"), "hot_loop");
        assert_eq!(short_name("app::Foo<T>::bar"), "bar");
        assert_eq!(short_name("ns::f(int, char)"), "f");
        assert_eq!(short_name("plain"), "plain");
    }

    #[test]
    fn attaches_files_that_mention_function() {
        let mut c = [culprit("app::hot_loop"), culprit("other_fn"), culprit("x")];
        attach_files(&mut c, &parse_unified_diff(DIFF));
        assert_eq!(c[0].files, vec!["src/hot.rs"]);
        assert!(c[1].files.is_empty());
        assert!(c[2].files.is_empty());
    }

    #[test]
    fn whole_word_matching_only() {
        assert!(contains_word("call hot_loop()", "hot_loop"));
        assert!(!contains_word("hot_loops()", "hot_loop"));
        assert!(!contains_word("my_hot_loop", "hot_loop"));
    }

    #[test]
    fn file_name_match_without_diff_mention() {
        let mut c = [culprit("app::parser::run")];
        let ch = [ChangedFile {
            path: "src/parser.rs".into(),
            diff: "+x\n".into(),
        }];
        attach_files(&mut c, &ch);
        assert_eq!(c[0].files, vec!["src/parser.rs"]);
    }
}
