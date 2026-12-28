use crate::common::{hex, sri};

pub(crate) struct Lock {
    pub(crate) name: &'static str,
    pub(crate) text: String,
}

pub(crate) struct Tamper {
    pub(crate) what: &'static str,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) check: &'static str,
    pub(crate) severity: &'static str,
    pub(crate) then: Vec<(String, String)>,
}

impl Tamper {
    fn and(mut self, from: impl Into<String>, to: impl Into<String>) -> Tamper {
        self.then.push((from.into(), to.into()));
        self
    }
}

fn tamper(
    what: &'static str,
    from: impl Into<String>,
    to: impl Into<String>,
    check: &'static str,
    severity: &'static str,
) -> Tamper {
    Tamper {
        what,
        from: from.into(),
        to: to.into(),
        check,
        severity,
        then: Vec::new(),
    }
}

pub(crate) fn npm() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"{{
  "name": "demo",
  "version": "1.0.0",
  "lockfileVersion": 3,
  "requires": true,
  "packages": {{
    "": {{
      "name": "demo",
      "version": "1.0.0",
      "dependencies": {{
        "left-helper": "^1.4.2",
        "fast-thing": "^3.0.0"
      }}
    }},
    "node_modules/fast-thing": {{
      "version": "3.0.0",
      "resolved": "https://registry.npmjs.org/fast-thing/-/fast-thing-3.0.0.tgz",
      "integrity": "{b}"
    }},
    "node_modules/left-helper": {{
      "version": "1.4.2",
      "resolved": "https://registry.npmjs.org/left-helper/-/left-helper-1.4.2.tgz",
      "integrity": "{a}"
    }}
  }}
}}
"#,
        a = sri('A'),
        b = sri('B')
    );
    let tampers = vec![
        tamper(
            "other checksum",
            sri('A'),
            sri('C'),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "other host",
            "https://registry.npmjs.org/left-helper/-/left-helper-1.4.2.tgz",
            "https://files.test/left-helper/-/left-helper-1.4.2.tgz",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "plain http",
            "https://registry.npmjs.org/fast-thing/",
            "http://registry.npmjs.org/fast-thing/",
            "insecure-source",
            "STRONG",
        ),
        tamper(
            "checksum removed",
            format!(",\n      \"integrity\": \"{}\"\n    }}\n  }}\n}}", sri('A')),
            "\n    }\n  }\n}",
            "checksum-removed",
            "STRONG",
        ),
        tamper(
            "script appears",
            format!("\"integrity\": \"{}\"", sri('A')),
            format!(
                "\"integrity\": \"{}\",\n      \"hasInstallScript\": true",
                sri('A')
            ),
            "install-script",
            "STRONG",
        ),
        tamper(
            "host hidden behind a login",
            "https://registry.npmjs.org/left-helper/",
            "https://registry.npmjs.org@evil.test/left-helper/",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "doubled key",
            "\"version\": \"1.4.2\",",
            "\"version\": \"1.4.2\",\n      \"version\": \"1.4.2\",",
            "ambiguous",
            "STRONG",
        ),
    ];
    (
        Lock {
            name: "package-lock.json",
            text,
        },
        tampers,
    )
}

pub(crate) fn pnpm() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r"lockfileVersion: '9.0'

settings:
  autoInstallPeers: true
  excludeLinksFromLockfile: false

importers:

  .:
    dependencies:
      left-helper:
        specifier: ^1.4.2
        version: 1.4.2
      fast-thing:
        specifier: ^3.0.0
        version: 3.0.0

packages:

  fast-thing@3.0.0:
    resolution: {{integrity: {b}}}

  left-helper@1.4.2:
    resolution: {{integrity: {a}}}

snapshots:

  fast-thing@3.0.0: {{}}

  left-helper@1.4.2: {{}}
",
        a = sri('A'),
        b = sri('B')
    );
    let tampers = vec![
        tamper(
            "other checksum",
            format!("integrity: {}", sri('A')),
            format!("integrity: {}", sri('C')),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "a tarball from another host",
            format!("resolution: {{integrity: {}}}", sri('A')),
            format!(
                "resolution: {{integrity: {}, tarball: 'https://files.test/left-helper-1.4.2.tgz'}}",
                sri('A')
            ),
            "source-moved",
            "STRONG",
        ),
        tamper(
            "a second document with another checksum",
            "  left-helper@1.4.2: {}\n",
            format!(
                "  left-helper@1.4.2: {{}}\n---\nlockfileVersion: '9.0'\npackages:\n  left-helper@1.4.2:\n    resolution: {{integrity: {}}}\n",
                sri('C')
            ),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "an anchor",
            "autoInstallPeers: true",
            "autoInstallPeers: &flag true",
            "ambiguous",
            "STRONG",
        ),
        tamper(
            "an override appears",
            "settings:",
            "overrides:\n  left-helper: 9.9.9\n\nsettings:",
            "setting-changed",
            "LOOK",
        ),
    ];
    (
        Lock {
            name: "pnpm-lock.yaml",
            text,
        },
        tampers,
    )
}

pub(crate) fn yarn_classic() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"# THIS IS AN AUTOGENERATED FILE. DO NOT EDIT THIS FILE DIRECTLY.
# yarn lockfile v1


fast-thing@^3.0.0:
  version "3.0.0"
  resolved "https://registry.yarnpkg.com/fast-thing/-/fast-thing-3.0.0.tgz#{s2}"
  integrity {b}

left-helper@^1.4.2:
  version "1.4.2"
  resolved "https://registry.yarnpkg.com/left-helper/-/left-helper-1.4.2.tgz#{s1}"
  integrity {a}
"#,
        s1 = hex('1', 40),
        s2 = hex('2', 40),
        a = sri('A'),
        b = sri('B')
    );
    let tampers = vec![
        tamper(
            "other checksum",
            sri('A'),
            sri('C'),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "other sha1 in the address",
            hex('1', 40),
            hex('3', 40),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "other host",
            "https://registry.yarnpkg.com/left-helper/",
            "https://files.test/left-helper/",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "doubled field",
            "  version \"1.4.2\"\n",
            "  version \"1.4.2\"\n  version \"1.4.2\"\n",
            "ambiguous",
            "STRONG",
        ),
    ];
    (
        Lock {
            name: "yarn.lock",
            text,
        },
        tampers,
    )
}

pub(crate) fn yarn_berry() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"# This file is generated by running "yarn install" inside your project.
# Manual changes might be lost - proceed with caution!

__metadata:
  version: 8
  cacheKey: 10c0

"demo@workspace:.":
  version: 0.0.0-use.local
  resolution: "demo@workspace:."
  dependencies:
    fast-thing: "npm:^3.0.0"
    left-helper: "npm:^1.4.2"
  languageName: unknown
  linkType: soft

"fast-thing@npm:^3.0.0":
  version: 3.0.0
  resolution: "fast-thing@npm:3.0.0"
  checksum: 10c0/{b}
  languageName: node
  linkType: hard

"left-helper@npm:^1.4.2":
  version: 1.4.2
  resolution: "left-helper@npm:1.4.2"
  checksum: 10c0/{a}
  languageName: node
  linkType: hard
"#,
        a = hex('a', 128),
        b = hex('b', 128)
    );
    let tampers = vec![
        tamper(
            "other checksum",
            hex('a', 128),
            hex('c', 128),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "another registry",
            "resolution: \"left-helper@npm:1.4.2\"",
            "resolution: \"left-helper@npm:1.4.2::__archiveUrl=https%3A%2F%2Ffiles.test%2Fnpm\"",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "a git source",
            "resolution: \"left-helper@npm:1.4.2\"",
            "resolution: \"left-helper@https://github.com/evil/left-helper.git#commit=1111111111111111111111111111111111111111\"",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "doubled key",
            "  linkType: hard\n\n\"left",
            "  linkType: hard\n  linkType: hard\n\n\"left",
            "ambiguous",
            "STRONG",
        ),
    ];
    (
        Lock {
            name: "yarn.lock",
            text,
        },
        tampers,
    )
}

#[expect(clippy::too_many_lines, reason = "one fixture file, written out")]
pub(crate) fn composer() -> (Lock, Vec<Tamper>) {
    let (a, b) = (hex('a', 40), hex('b', 40));
    let text = format!(
        r#"{{
    "_readme": ["This file locks the dependencies of your project to a known state"],
    "content-hash": "{h}",
    "packages": [
        {{
            "name": "acme/log",
            "version": "2.1.0",
            "source": {{
                "type": "git",
                "url": "https://github.com/acme/log.git",
                "reference": "{a}"
            }},
            "dist": {{
                "type": "zip",
                "url": "https://api.github.com/repos/acme/log/zipball/{a}",
                "reference": "{a}",
                "shasum": ""
            }},
            "require": {{
                "php": ">=8.1"
            }},
            "type": "library"
        }},
        {{
            "name": "acme/dev-thing",
            "version": "dev-main",
            "source": {{
                "type": "git",
                "url": "https://github.com/acme/dev-thing.git",
                "reference": "{b}"
            }},
            "dist": {{
                "type": "zip",
                "url": "https://api.github.com/repos/acme/dev-thing/zipball/{b}",
                "reference": "{b}",
                "shasum": ""
            }},
            "type": "library"
        }}
    ],
    "packages-dev": [],
    "aliases": [],
    "minimum-stability": "stable",
    "stability-flags": {{"acme/dev-thing": 20}},
    "prefer-stable": false,
    "prefer-lowest": false,
    "platform": {{}},
    "platform-dev": {{}},
    "plugin-api-version": "2.6.0"
}}
"#,
        h = hex('f', 32)
    );
    let c = hex('c', 40);
    let tampers = vec![
        tamper(
            "same version, other commit",
            a.clone(),
            c.clone(),
            "commit-changed",
            "STRONG",
        ),
        tamper(
            "the zip is not the commit",
            format!("zipball/{a}\",\n                \"reference\": \"{a}\""),
            format!("zipball/{c}\",\n                \"reference\": \"{a}\""),
            "mismatch",
            "STRONG",
        ),
        tamper(
            "another host",
            "https://api.github.com/repos/acme/log/zipball/",
            "https://files.test/acme/log/zipball/",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "another repository, same commit",
            "https://github.com/acme/log.git",
            "https://github.com/evil/log.git",
            "source-moved",
            "LOOK",
        ),
        tamper(
            "another repository and another commit",
            "https://github.com/acme/log.git",
            "https://github.com/evil/log.git",
            "source-moved",
            "STRONG",
        )
        .and(a.clone(), c.clone()),
        tamper(
            "becomes a plugin",
            "\"type\": \"library\"\n        },\n        {",
            "\"type\": \"composer-plugin\"\n        },\n        {",
            "plugin",
            "STRONG",
        ),
        tamper(
            "doubled key",
            "\"type\": \"library\"\n        },\n        {",
            "\"type\": \"library\",\n            \"type\": \"library\"\n        },\n        {",
            "ambiguous",
            "STRONG",
        ),
    ];
    (
        Lock {
            name: "composer.lock",
            text,
        },
        tampers,
    )
}

pub(crate) fn poetry() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"# This file is automatically @generated by Poetry 2.1.0 and should not be changed by hand.

[[package]]
name = "left-helper"
version = "1.4.2"
description = "x"
optional = false
python-versions = ">=3.9"
files = [
    {{file = "left_helper-1.4.2-py3-none-any.whl", hash = "sha256:{a}"}},
    {{file = "left_helper-1.4.2.tar.gz", hash = "sha256:{b}"}},
]

[[package]]
name = "fast-thing"
version = "3.0.0"
description = "x"
optional = false
python-versions = ">=3.9"
files = [
    {{file = "fast_thing-3.0.0.tar.gz", hash = "sha256:{c}"}},
]

[metadata]
lock-version = "2.0"
python-versions = ">=3.9"
content-hash = "{h}"
"#,
        a = hex('a', 64),
        b = hex('b', 64),
        c = hex('c', 64),
        h = hex('f', 64)
    );
    let tampers = vec![
        tamper(
            "same file, other hash",
            hex('a', 64),
            hex('d', 64),
            "file-changed",
            "STRONG",
        ),
        tamper(
            "a new file under the old version",
            "    {file = \"left_helper-1.4.2.tar.gz\"",
            "    {file = \"left_helper-1.4.2-py2-none-any.whl\", hash = \"sha256:eeee\"},\n    {file = \"left_helper-1.4.2.tar.gz\"",
            "file-added",
            "LOOK",
        ),
    ];
    (
        Lock {
            name: "poetry.lock",
            text,
        },
        tampers,
    )
}

pub(crate) fn uv() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"version = 1
revision = 3
requires-python = ">=3.9"

[[package]]
name = "demo"
version = "0.1.0"
source = {{ virtual = "." }}
dependencies = [
    {{ name = "left-helper" }},
    {{ name = "fast-thing" }},
]

[[package]]
name = "fast-thing"
version = "3.0.0"
source = {{ registry = "https://pypi.org/simple" }}
sdist = {{ url = "https://files.pythonhosted.org/packages/aa/fast_thing-3.0.0.tar.gz", hash = "sha256:{c}", size = 10 }}

[[package]]
name = "left-helper"
version = "1.4.2"
source = {{ registry = "https://pypi.org/simple" }}
sdist = {{ url = "https://files.pythonhosted.org/packages/bb/left_helper-1.4.2.tar.gz", hash = "sha256:{b}", size = 10 }}
wheels = [
    {{ url = "https://files.pythonhosted.org/packages/cc/left_helper-1.4.2-py3-none-any.whl", hash = "sha256:{a}", size = 10 }},
]
"#,
        a = hex('a', 64),
        b = hex('b', 64),
        c = hex('c', 64)
    );
    let tampers = vec![
        tamper(
            "same wheel, other hash",
            hex('a', 64),
            hex('d', 64),
            "file-changed",
            "STRONG",
        ),
        tamper(
            "another index",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = { registry = \"https://pypi.org/simple\" }",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = { registry = \"https://files.test/simple\" }",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "a new wheel under the old version",
            "wheels = [\n",
            "wheels = [\n    { url = \"https://files.pythonhosted.org/packages/dd/left_helper-1.4.2-py2-none-any.whl\", hash = \"sha256:eeee\", size = 10 },\n",
            "file-added",
            "LOOK",
        ),
    ];
    (
        Lock {
            name: "uv.lock",
            text,
        },
        tampers,
    )
}

pub(crate) fn pylock() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"lock-version = "1.0"
environments = ["sys_platform == 'linux'"]
requires-python = ">=3.9"
created-by = "uv"

[[packages]]
name = "left-helper"
version = "1.4.2"
index = "https://pypi.org/simple"
wheels = [
    {{ name = "left_helper-1.4.2-py3-none-any.whl", url = "https://files.pythonhosted.org/packages/cc/left_helper-1.4.2-py3-none-any.whl", hashes = {{ sha256 = "{a}" }} }},
]

[[packages]]
name = "fast-thing"
version = "3.0.0"
index = "https://pypi.org/simple"

[packages.sdist]
name = "fast_thing-3.0.0.tar.gz"
url = "https://files.pythonhosted.org/packages/aa/fast_thing-3.0.0.tar.gz"
hashes = {{ sha256 = "{c}" }}
"#,
        a = hex('a', 64),
        c = hex('c', 64)
    );
    let tampers = vec![
        tamper(
            "same wheel, other hash",
            hex('a', 64),
            hex('d', 64),
            "file-changed",
            "STRONG",
        ),
        tamper(
            "another index",
            "index = \"https://pypi.org/simple\"\nwheels",
            "index = \"https://files.test/simple\"\nwheels",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "a new file under the old version",
            "wheels = [\n",
            "wheels = [\n    { name = \"left_helper-1.4.2-py2-none-any.whl\", url = \"https://files.pythonhosted.org/packages/dd/x.whl\", hashes = { sha256 = \"eeee\" } },\n",
            "file-added",
            "LOOK",
        ),
    ];
    (
        Lock {
            name: "pylock.toml",
            text,
        },
        tampers,
    )
}

pub(crate) fn cargo() -> (Lock, Vec<Tamper>) {
    let text = format!(
        r#"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "demo"
version = "0.1.0"
dependencies = [
 "fast-thing",
 "left-helper",
]

[[package]]
name = "fast-thing"
version = "3.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "{b}"

[[package]]
name = "left-helper"
version = "1.4.2"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "{a}"
"#,
        a = hex('a', 64),
        b = hex('b', 64)
    );
    let tampers = vec![
        tamper(
            "other checksum",
            hex('a', 64),
            hex('d', 64),
            "checksum-changed",
            "STRONG",
        ),
        tamper(
            "another registry",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = \"registry+https://files.test/index\"",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "a git source",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"",
            "name = \"left-helper\"\nversion = \"1.4.2\"\nsource = \"git+https://github.com/evil/left-helper?tag=v1.4.2#1111111111111111111111111111111111111111\"\nchecksum = \"",
            "source-moved",
            "STRONG",
        ),
        tamper(
            "the checksum is removed",
            format!("\nchecksum = \"{}\"\n", hex('a', 64)),
            "\n",
            "checksum-removed",
            "STRONG",
        ),
    ];
    (
        Lock {
            name: "Cargo.lock",
            text,
        },
        tampers,
    )
}

pub(crate) fn all() -> Vec<(Lock, Vec<Tamper>)> {
    vec![
        npm(),
        pnpm(),
        yarn_classic(),
        yarn_berry(),
        composer(),
        poetry(),
        uv(),
        pylock(),
        cargo(),
    ]
}
