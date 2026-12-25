//! Snippet variables: `{{name}}` or `{{name:default}}`. `\{{` is a literal `{{`.

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct SnippetVariable {
    pub name: String,
    pub default_value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Deserialize)]
pub struct VariableValue {
    pub name: String,
    pub value: String,
}

enum Part<'a> {
    Text(&'a str),
    Var { name: &'a str, default: &'a str, raw: &'a str },
}

fn parts(script: &str) -> Vec<Part<'_>> {
    let mut out = vec![];
    let mut rest = script;
    while let Some(at) = rest.find("{{") {
        if rest[..at].ends_with('\\') {
            out.push(Part::Text(&rest[..at - 1]));
            out.push(Part::Text("{{"));
            rest = &rest[at + 2..];
            continue;
        }
        let Some(len) = rest[at..].find("}}") else { break };
        let raw = &rest[at..at + len + 2];
        let body = &raw[2..raw.len() - 2];
        let (name, default) = body.split_once(':').unwrap_or((body, ""));
        let name = name.trim();
        out.push(Part::Text(&rest[..at]));
        // Go templates (`{{.Names}}` in docker commands) are common in scripts: only plain
        // identifiers are ours.
        let ok = name.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '));
        out.push(if ok { Part::Var { name, default, raw } } else { Part::Text(raw) });
        rest = &rest[at + len + 2..];
    }
    out.push(Part::Text(rest));
    out
}

pub fn parse_variables(script: &str) -> Vec<SnippetVariable> {
    let mut out: Vec<SnippetVariable> = vec![];
    for p in parts(script) {
        if let Part::Var { name, default, .. } = p {
            match out.iter_mut().find(|v| v.name == name) {
                Some(v) if v.default_value.is_empty() => v.default_value = default.into(),
                Some(_) => {}
                None => out.push(SnippetVariable { name: name.into(), default_value: default.into() }),
            }
        }
    }
    out
}

/// Fills in the variables. Values are inserted as typed, exactly as if the user had edited the
/// script; anything without a value or default stays visible as `{{name}}`.
pub fn render(script: &str, values: &[VariableValue]) -> String {
    let defaults = parse_variables(script);
    parts(script)
        .into_iter()
        .map(|p| match p {
            Part::Text(t) => t.to_owned(),
            Part::Var { name, raw, .. } => values
                .iter()
                .find(|v| v.name == name)
                .map(|v| v.value.clone())
                .or_else(|| {
                    defaults.iter().find(|v| v.name == name && !v.default_value.is_empty()).map(|v| v.default_value.clone())
                })
                .unwrap_or_else(|| raw.to_owned()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables() {
        let s = "ssh {{user:root}}@{{host}} docker ps --format '{{.Names}}' \\{{x}} {{user}}";
        let v = parse_variables(s);
        assert_eq!(v.iter().map(|v| (&*v.name, &*v.default_value)).collect::<Vec<_>>(), [("user", "root"), ("host", "")]);
        let out = render(s, &[VariableValue { name: "host".into(), value: "db {{user}}".into() }]);
        assert_eq!(out, "ssh root@db {{user}} docker ps --format '{{.Names}}' {{x}} root");
        assert_eq!(render("{{a}} {{", &[]), "{{a}} {{");
    }
}
