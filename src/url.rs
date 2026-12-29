//! Addresses from lock files, taken apart the way a browser or a package
//! manager does, and never printed with a login in them.

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Url {
    pub(crate) scheme: String,
    pub(crate) host: String,
    pub(crate) path: String,
    pub(crate) query: String,
    pub(crate) fragment: String,
}

pub(crate) fn parse(text: &str) -> Option<Url> {
    let text = text.trim();
    let (scheme, rest) = text.split_once("://")?;
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        || !scheme.starts_with(|c: char| c.is_ascii_alphabetic())
    {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let web = scheme == "http"
        || scheme == "https"
        || scheme.ends_with("+http")
        || scheme.ends_with("+https");
    let end = rest
        .find(|c| matches!(c, '/' | '?' | '#') || (web && c == '\\'))
        .unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let hostport = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = host_of(hostport);
    let after = after.replace('\\', "/");
    let (before_fragment, fragment) = after.split_once('#').unwrap_or((&after, ""));
    let (path, query) = before_fragment
        .split_once('?')
        .unwrap_or((before_fragment, ""));
    Some(Url {
        scheme,
        host,
        path: path.to_owned(),
        query: query.to_owned(),
        fragment: fragment.to_owned(),
    })
}

fn host_of(hostport: &str) -> String {
    let host = if hostport.starts_with('[') {
        hostport.split_once(']').map_or(hostport, |(host, _)| host)
    } else {
        hostport.split_once(':').map_or(hostport, |(host, _)| host)
    };
    host.trim_end_matches('.').to_ascii_lowercase()
}

impl Url {
    pub(crate) fn is_plain_http(&self) -> bool {
        self.scheme == "http" || self.scheme.ends_with("+http")
    }

    /// The host and the first two path parts: who owns the repository.
    pub(crate) fn repository(&self) -> String {
        let mut parts = self.path.split('/').filter(|part| !part.is_empty());
        let owner = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let name = name.strip_suffix(".git").unwrap_or(name);
        format!(
            "{}/{}/{}",
            canonical_host(&self.host),
            owner.to_ascii_lowercase(),
            name.to_ascii_lowercase()
        )
    }
}

/// The same registry or forge under its other names.
pub(crate) fn canonical_host(host: &str) -> &str {
    match host {
        "registry.yarnpkg.com" | "registry.npmjs.com" | "registry.npmjs.org" => {
            "registry.npmjs.org"
        }
        "api.github.com" | "codeload.github.com" | "www.github.com" | "github.com" => "github.com",
        other => other,
    }
}

/// Hides logins and query values in every address inside a text: behind
/// another address, percent-encoded, without a scheme, with a slash in the
/// password.
pub(crate) fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        if !token.is_empty() {
            out.push_str(&mask_token(token));
            token.clear();
        }
    };
    for character in text.chars() {
        if character.is_whitespace() || matches!(character, '"' | '\'' | '<' | '>' | '`') {
            flush(&mut token, &mut out);
            out.push(character);
        } else {
            token.push(character);
        }
    }
    flush(&mut token, &mut out);
    out
}

fn mask_token(token: &str) -> String {
    let plain = mask_plain(token);
    if !token.contains('%') {
        return plain;
    }
    let decoded = decode(token);
    let masked = mask_plain(&decoded);
    if masked == decoded { plain } else { masked }
}

fn decode(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut rest = token;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let hit = ["%40", "%3a", "%3A", "%2f", "%2F"]
            .iter()
            .find(|code| tail.starts_with(**code));
        if let Some(code) = hit {
            out.push(match code.to_ascii_lowercase().as_str() {
                "%40" => '@',
                "%3a" => ':',
                _ => '/',
            });
            rest = &tail[3..];
        } else {
            out.push('%');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

fn mask_plain(token: &str) -> String {
    let mut text = token.to_owned();
    let mut from = 0;
    while let Some(found) = text[from..].find('@') {
        let at = from + found;
        let before = &text[..at];
        let login_start = before.rfind("//").map_or(0, |slash| slash + 2);
        let login = &text[login_start..at];
        let previous_is_slash = before.ends_with('/');
        let after_scheme = text[..login_start].ends_with("://");
        if !previous_is_slash && (login.contains(':') || (after_scheme && login != "git")) {
            text.replace_range(login_start..at, "***");
            from = login_start + 4;
        } else {
            from = at + 1;
        }
    }
    if text.contains("://")
        && let Some(query) = text.find('?')
    {
        let end = text[query..]
            .find('#')
            .map_or(text.len(), |hash| query + hash);
        text.replace_range(query + 1..end, "*");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_an_address_apart_like_a_browser() {
        let url = parse("https://registry.npmjs.org@evil.test/x.tgz").unwrap();
        assert_eq!(url.host, "evil.test");
        let url = parse("https://evil.test\\@registry.npmjs.org/x.tgz").unwrap();
        assert_eq!(url.host, "evil.test");
        let url = parse("HTTPS://User:Pw@Files.Test.:8443/a/b.tgz?x=1#abc").unwrap();
        assert_eq!(
            (url.scheme.as_str(), url.host.as_str(), url.path.as_str()),
            ("https", "files.test", "/a/b.tgz")
        );
        assert_eq!((url.query.as_str(), url.fragment.as_str()), ("x=1", "abc"));
        assert!(parse("registry.npmjs.org/x").is_none());
        assert!(parse("1http://x").is_none());
    }

    #[test]
    fn hides_logins_and_query_values() {
        assert_eq!(
            mask("from https://bob:s3cret@host.test/a?token=abc#sha now"),
            "from https://***@host.test/a?*#sha now"
        );
        assert_eq!(
            mask("git+ssh://git@github.com/o/r.git"),
            "git+ssh://git@github.com/o/r.git"
        );
        assert_eq!(mask("no address"), "no address");
    }

    #[test]
    fn names_the_repository() {
        let url = parse("https://github.com/Acme/Log.git").unwrap();
        assert_eq!(url.repository(), "github.com/acme/log");
    }
}
