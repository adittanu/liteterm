//! Snippet placeholders: `{{name}}`, or `{{name:default}}` with a value to
//! start from. A name starts with a letter or underscore, so Go and Helm
//! templates (`docker ps --format '{{.Names}}'`, `{{ json . }}`) pass through
//! untouched.

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static VAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*([A-Za-z_][A-Za-z0-9_-]*)\s*(?::([^{}]*))?\}\}").unwrap());

#[derive(Clone, Debug, PartialEq)]
pub struct SnippetVar {
    pub name: String,
    /// From `{{name:default}}`; empty when none was given
    pub fallback: String,
}

/// Each placeholder once, in order of first appearance
pub fn snippet_vars(command: &str) -> Vec<SnippetVar> {
    let mut out: Vec<SnippetVar> = Vec::new();
    for m in VAR.captures_iter(command) {
        let fallback = m.get(2).map_or("", |f| f.as_str().trim());
        match out.iter_mut().find(|v| v.name == m[1]) {
            None => out.push(SnippetVar { name: m[1].into(), fallback: fallback.into() }),
            Some(v) if v.fallback.is_empty() => v.fallback = fallback.into(),
            Some(_) => {}
        }
    }
    out
}

/// The command with every placeholder swapped for its value
pub fn fill_snippet(command: &str, values: &HashMap<String, String>) -> String {
    VAR.replace_all(command, |m: &regex::Captures| {
        values
            .get(&m[1])
            .cloned()
            .unwrap_or_else(|| m.get(2).map_or(String::new(), |f| f.as_str().trim().to_string()))
    })
    .into_owned()
}

/// Code copied from docs or a console transcript often carries "$ " prompts.
/// Strip them only when every non-empty line has one, so a real `$VAR` line is
/// never touched.
pub fn strip_prompts(code: &str) -> String {
    let code = code.trim_end();
    let bare = |l: &str| l.trim_start().strip_prefix("$ ").map(str::to_string);
    let filled: Vec<&str> = code.lines().filter(|l| !l.trim().is_empty()).collect();
    if !filled.is_empty() && filled.iter().all(|l| bare(l).is_some()) {
        return code.lines().map(|l| bare(l).unwrap_or_else(|| l.to_string())).collect::<Vec<_>>().join("\n");
    }
    code.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_once_with_the_first_default() {
        let vars = snippet_vars("deploy {{env}} {{ tag : v1 }} {{env:prod}} {{.Names}} {{ json . }}");
        assert_eq!(vars.len(), 2);
        assert_eq!((vars[0].name.as_str(), vars[0].fallback.as_str()), ("env", "prod"));
        assert_eq!((vars[1].name.as_str(), vars[1].fallback.as_str()), ("tag", "v1"));
    }

    #[test]
    fn filling_leaves_templates_alone() {
        let values = HashMap::from([("env".to_string(), "staging".to_string())]);
        assert_eq!(fill_snippet("x {{env}} {{tag:v1}} {{.Names}}", &values), "x staging v1 {{.Names}}");
    }

    #[test]
    fn prompts_go_only_when_every_line_has_one() {
        assert_eq!(strip_prompts("$ ls\n\n$ pwd\n"), "ls\n\npwd");
        assert_eq!(strip_prompts("$ ls\nout"), "$ ls\nout");
        assert_eq!(strip_prompts("$HOME/x"), "$HOME/x");
    }
}
