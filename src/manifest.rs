//! What the project itself asks for, read from the manifest beside a lock
//! file. A change in what it asks for explains a change of source.

use std::collections::BTreeMap;

use crate::format::python::normalize;
use crate::model::Format;
use crate::value::{Value, dump, field};

pub(crate) const SOURCES: &str = "@sources";

pub(crate) fn file_name(format: Format) -> &'static str {
    match format {
        Format::Npm | Format::Pnpm | Format::YarnClassic | Format::YarnBerry => "package.json",
        Format::Composer => "composer.json",
        Format::Poetry | Format::Pylock | Format::Uv => "pyproject.toml",
        Format::Cargo => "Cargo.toml",
    }
}

pub(crate) fn key(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

fn put(into: &mut BTreeMap<String, String>, name: &str, spec: &str) {
    let slot = into.entry(key(name)).or_default();
    if !slot.is_empty() {
        slot.push_str(" | ");
    }
    slot.push_str(spec);
}

fn map_into(into: &mut BTreeMap<String, String>, value: Option<&Value>) {
    for entry in value
        .and_then(Value::map)
        .map_or(&[][..], |map| &map.entries)
    {
        put(into, &entry.key, &dump(&entry.value));
    }
}

pub(crate) fn declared(format: Format, manifest: &Value) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    match format {
        Format::Npm | Format::Pnpm | Format::YarnClassic | Format::YarnBerry => {
            for kind in [
                "dependencies",
                "devDependencies",
                "optionalDependencies",
                "peerDependencies",
                "overrides",
                "resolutions",
            ] {
                map_into(&mut out, field(manifest, kind));
            }
            if let Some(pnpm) = field(manifest, "pnpm") {
                map_into(&mut out, field(pnpm, "overrides"));
            }
        }
        Format::Composer => {
            map_into(&mut out, field(manifest, "require"));
            map_into(&mut out, field(manifest, "require-dev"));
            if let Some(value) = field(manifest, "repositories") {
                out.insert(SOURCES.into(), dump(value));
            }
        }
        Format::Poetry | Format::Pylock | Format::Uv => python(&mut out, manifest),
        Format::Cargo => cargo(&mut out, manifest),
    }
    out
}

fn specs_into(out: &mut BTreeMap<String, String>, list: Option<&Value>) {
    for item in list.and_then(Value::list).unwrap_or_default() {
        if let Some(text) = item.text() {
            let end = text
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
                .unwrap_or(text.len());
            put(out, &normalize(&text[..end]), text);
        }
    }
}

fn python(out: &mut BTreeMap<String, String>, manifest: &Value) {
    if let Some(project) = field(manifest, "project") {
        specs_into(out, field(project, "dependencies"));
        for entry in field(project, "optional-dependencies")
            .and_then(Value::map)
            .map_or(&[][..], |map| &map.entries)
        {
            specs_into(out, Some(&entry.value));
        }
    }
    for entry in field(manifest, "dependency-groups")
        .and_then(Value::map)
        .map_or(&[][..], |map| &map.entries)
    {
        specs_into(out, Some(&entry.value));
    }
    let Some(tool) = field(manifest, "tool") else {
        return;
    };
    if let Some(poetry) = field(tool, "poetry") {
        map_into(out, field(poetry, "dependencies"));
        map_into(out, field(poetry, "dev-dependencies"));
        for group in field(poetry, "group")
            .and_then(Value::map)
            .map_or(&[][..], |map| &map.entries)
        {
            map_into(out, field(&group.value, "dependencies"));
        }
        if let Some(value) = field(poetry, "source") {
            out.insert(SOURCES.into(), dump(value));
        }
    }
    if let Some(uv) = field(tool, "uv") {
        map_into(out, field(uv, "sources"));
        let mut pieces = Vec::new();
        for name in ["index", "index-url", "extra-index-url", "find-links"] {
            if let Some(value) = field(uv, name) {
                pieces.push(dump(value));
            }
        }
        if !pieces.is_empty() {
            out.insert(SOURCES.into(), pieces.join(" "));
        }
    }
}

fn cargo(out: &mut BTreeMap<String, String>, manifest: &Value) {
    let tables = |holder: &Value, out: &mut BTreeMap<String, String>| {
        for kind in ["dependencies", "dev-dependencies", "build-dependencies"] {
            map_into(out, field(holder, kind));
        }
    };
    tables(manifest, out);
    if let Some(workspace) = field(manifest, "workspace") {
        map_into(out, field(workspace, "dependencies"));
    }
    for target in field(manifest, "target")
        .and_then(Value::map)
        .map_or(&[][..], |map| &map.entries)
    {
        tables(&target.value, out);
    }
    for entry in field(manifest, "patch")
        .and_then(Value::map)
        .map_or(&[][..], |map| &map.entries)
    {
        map_into(out, Some(&entry.value));
    }
    for entry in field(manifest, "replace")
        .and_then(Value::map)
        .map_or(&[][..], |map| &map.entries)
    {
        let name = entry.key.split(':').next().unwrap_or(&entry.key);
        put(out, name, &dump(&entry.value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    #[test]
    fn reads_what_a_package_json_asks_for() {
        let tree = json::parse(r#"{"dependencies":{"a":"^1"},"devDependencies":{"B_c":"github:o/r"},"overrides":{"x":"1.0.0"}}"#).unwrap();
        let map = declared(Format::Npm, &tree.root);
        assert_eq!(map.get("a").map(String::as_str), Some("\"^1\""));
        assert!(map.contains_key("b-c") && map.contains_key("x"));
    }

    #[test]
    fn reads_requirement_strings_of_a_pyproject() {
        let tree = crate::tomlv::parse("[project]\ndependencies = [\"Foo_Bar>=1; python_version>'3'\"]\n[tool.uv.sources]\nx = {git = \"https://h/x\"}\n").unwrap();
        let map = declared(Format::Uv, &tree.root);
        assert!(map.contains_key("foo-bar") && map.contains_key("x"));
    }

    #[test]
    fn reads_composer_poetry_and_cargo_manifests() {
        let tree = json::parse(r#"{"require":{"A/B":"^1"},"require-dev":{"c/d":"*"},"repositories":[{"type":"vcs","url":"https://h/x"}]}"#).unwrap();
        let map = declared(Format::Composer, &tree.root);
        assert!(map.contains_key("a/b") && map.contains_key("c/d") && map.contains_key(SOURCES));
        let tree = crate::tomlv::parse("[tool.poetry.dependencies]\nfoo = \"^1\"\n[tool.poetry.group.dev.dependencies]\nbar = \"*\"\n[[tool.poetry.source]]\nname = \"x\"\n[dependency-groups]\ndev = [\"baz>=1\"]\n[project.optional-dependencies]\nextra = [\"qux\"]\n").unwrap();
        let map = declared(Format::Poetry, &tree.root);
        for name in ["foo", "bar", "baz", "qux", SOURCES] {
            assert!(map.contains_key(name), "{name}");
        }
        let tree = crate::tomlv::parse("[dependencies]\na_b = \"1\"\n[target.'cfg(unix)'.dependencies]\nu = \"1\"\n[workspace.dependencies]\nw = \"1\"\n[replace]\n\"r:1.0.0\" = { git = \"https://h/r\" }\n[patch.crates-io]\np = { path = \"../p\" }\n").unwrap();
        let map = declared(Format::Cargo, &tree.root);
        for name in ["a-b", "u", "w", "r", "p"] {
            assert!(map.contains_key(name), "{name}");
        }
    }
}
