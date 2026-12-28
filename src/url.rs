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

/// Hides logins and query values in every address inside a text.
pub(crate) fn mask(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`'))
            .unwrap_or(after.len());
        let (address, tail) = after.split_at(end);
        out.push_str(&mask_address(address));
        rest = tail;
    }
    out.push_str(rest);
    out
}

fn mask_address(address: &str) -> String {
    let authority_end = address.find(['/', '?', '#']).unwrap_or(address.len());
    let (authority, after) = address.split_at(authority_end);
    let authority = match authority.rsplit_once('@') {
        Some(("git", host)) => format!("git@{host}"),
        Some((_, host)) => format!("***@{host}"),
        None => authority.to_owned(),
    };
    let (path, fragment) = match after.split_once('#') {
        Some((path, fragment)) => (path, Some(fragment)),
        None => (after, None),
    };
    let path = match path.split_once('?') {
        Some((path, _)) => format!("{path}?*"),
        None => path.to_owned(),
    };
    match fragment {
        Some(fragment) => format!("{authority}{path}#{fragment}"),
        None => format!("{authority}{path}"),
    }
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
