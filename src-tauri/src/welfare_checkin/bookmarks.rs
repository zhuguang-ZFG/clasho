use super::model::{
    BookmarkImportError, BookmarkImportPreview, BookmarkRejectReason, RejectedBookmark,
    SiteCandidate,
};
use serde_json::Value;
use std::net::{Ipv4Addr, Ipv6Addr};
use url::{Host, Url};

pub const MAX_BOOKMARK_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 20_000;
const MAX_DEPTH: usize = 32;
const MAX_TITLE_CHARS: usize = 256;
const MAX_URL_CHARS: usize = 4_096;

pub(crate) fn parse_chrome_bookmarks_json(
    bytes: &[u8],
) -> Result<BookmarkImportPreview, BookmarkImportError> {
    if bytes.len() > MAX_BOOKMARK_FILE_BYTES {
        return Err(BookmarkImportError::TooLarge);
    }
    let root: Value =
        serde_json::from_slice(bytes).map_err(|_| BookmarkImportError::InvalidJson)?;
    if root.get("roots").and_then(Value::as_object).is_none() {
        return Err(BookmarkImportError::UnsupportedFormat);
    }

    let mut context = ParseContext::default();
    let roots = root["roots"].as_object().expect("checked above");
    for root_node in roots.values() {
        context.visit(root_node, &mut Vec::new(), 0)?;
    }
    Ok(BookmarkImportPreview {
        candidates: context.candidates,
        rejected: context.rejected,
        duplicate_count: context.duplicate_count,
    })
}

#[derive(Default)]
struct ParseContext {
    nodes: usize,
    candidates: Vec<SiteCandidate>,
    rejected: Vec<RejectedBookmark>,
    origins: std::collections::HashSet<String>,
    duplicate_count: usize,
}

impl ParseContext {
    fn visit(
        &mut self,
        node: &Value,
        folders: &mut Vec<String>,
        depth: usize,
    ) -> Result<(), BookmarkImportError> {
        if depth > MAX_DEPTH {
            return Err(BookmarkImportError::TooDeep);
        }
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(BookmarkImportError::TooManyNodes);
        }
        let Some(object) = node.as_object() else {
            return Ok(());
        };
        let title = object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if title.chars().count() > MAX_TITLE_CHARS {
            return Ok(());
        }
        match object.get("type").and_then(Value::as_str) {
            Some("folder") => {
                if !title.is_empty() {
                    folders.push(title.to_owned());
                }
                if let Some(children) = object.get("children").and_then(Value::as_array) {
                    for child in children {
                        self.visit(child, folders, depth + 1)?;
                    }
                }
                if !title.is_empty() {
                    folders.pop();
                }
            }
            Some("url") => {
                let url_text = object
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                match normalize_origin(url_text) {
                    Ok(origin) => {
                        if self.origins.insert(origin.clone()) {
                            self.candidates.push(SiteCandidate {
                                title: title.to_owned(),
                                origin,
                                folder_path: folders.clone(),
                            });
                        } else {
                            self.duplicate_count += 1;
                        }
                    }
                    Err(reason) => self.rejected.push(RejectedBookmark {
                        title: title.to_owned(),
                        reason,
                    }),
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn normalize_origin(input: &str) -> Result<String, BookmarkRejectReason> {
    if input.chars().count() > MAX_URL_CHARS {
        return Err(BookmarkRejectReason::TooLong);
    }
    let parsed = Url::parse(input).map_err(|_| BookmarkRejectReason::InvalidUrl)?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(BookmarkRejectReason::UnsupportedScheme);
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(BookmarkRejectReason::EmbeddedCredentials);
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(BookmarkRejectReason::QueryOrFragment);
    }
    let host = parsed.host().ok_or(BookmarkRejectReason::InvalidUrl)?;
    if is_local_or_private_host(&host) {
        return Err(BookmarkRejectReason::LocalOrPrivateAddress);
    }
    Ok(parsed.origin().ascii_serialization())
}

fn is_local_or_private_host(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            domain == "localhost"
                || domain.ends_with(".localhost")
                || domain.ends_with(".local")
                || domain.ends_with(".internal")
        }
        Host::Ipv4(address) => !is_public_ipv4(*address),
        Host::Ipv6(address) => !is_public_ipv6(*address),
    }
}

fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0)
        || (a == 192 && b == 0 && ip.octets()[2] == 2)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && ip.octets()[2] == 100)
        || (a == 203 && b == 0 && ip.octets()[2] == 113))
}

fn is_public_ipv6(ip: Ipv6Addr) -> bool {
    let segments = ip.segments();
    let v4_mapped = ip.to_ipv4_mapped().is_some_and(|v4| !is_public_ipv4(v4));
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00 // unique-local fc00::/7
        || (segments[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        || (segments[0] & 0xff00) == 0xff00
        || v4_mapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: Value) -> Result<BookmarkImportPreview, BookmarkImportError> {
        parse_chrome_bookmarks_json(&serde_json::to_vec(&value).unwrap())
    }

    fn folder(children: Vec<Value>) -> Value {
        json!({"type":"folder", "name":"AI公益", "children":children})
    }

    fn link(name: &str, url: &str) -> Value {
        json!({"type":"url", "name":name, "url":url})
    }

    #[test]
    fn extracts_chrome_folders_urls_and_deduplicates_origin() {
        let preview = parse(json!({"roots":{"bookmark_bar":folder(vec![
            link("站点一", "https://Example.com:443/path"),
            link("重复", "https://example.com/other"),
            json!({"type":"folder", "name":"分组", "children":[link("站点二", "https://other.example/path")]})
        ])}})).unwrap();

        assert_eq!(preview.candidates.len(), 2);
        assert_eq!(preview.candidates[0].origin, "https://example.com");
        assert_eq!(preview.candidates[0].folder_path, vec!["AI公益"]);
        assert_eq!(preview.candidates[1].folder_path, vec!["AI公益", "分组"]);
        assert_eq!(preview.duplicate_count, 1);
    }

    #[test]
    fn rejects_unsupported_and_credential_bearing_urls_without_echoing_values() {
        let preview = parse(json!({"roots":{"other":folder(vec![
            link("script", "javascript:alert(1)"),
            link("credentials", "https://alice:secret@example.com/path"),
            link("query", "https://example.com/?token=secret")
        ])}}))
        .unwrap();

        assert!(preview.candidates.is_empty());
        assert_eq!(
            preview.rejected[0].reason,
            BookmarkRejectReason::UnsupportedScheme
        );
        assert_eq!(
            preview.rejected[1].reason,
            BookmarkRejectReason::EmbeddedCredentials
        );
        assert_eq!(
            preview.rejected[2].reason,
            BookmarkRejectReason::QueryOrFragment
        );
        let output = format!("{:?}", preview.rejected);
        assert!(!output.contains("secret"));
        assert!(!output.contains("token"));
    }

    #[test]
    fn rejects_local_private_and_reserved_ip_literals_and_local_domains() {
        for url in [
            "http://127.0.0.1/",
            "http://10.1.2.3/",
            "http://169.254.10.2/",
            "http://192.0.2.1/",
            "http://[::1]/",
            "http://[fc00::1]/",
            "http://router.local/",
            "https://example.localhost/",
        ] {
            assert_eq!(
                normalize_origin(url),
                Err(BookmarkRejectReason::LocalOrPrivateAddress),
                "{url}"
            );
        }
        assert_eq!(
            normalize_origin("https://example.com:443/a?b=1"),
            Err(BookmarkRejectReason::QueryOrFragment)
        );
    }

    #[test]
    fn rejects_netscape_html_and_wrong_json_root() {
        assert_eq!(
            parse_chrome_bookmarks_json(b"<!DOCTYPE NETSCAPE-Bookmark-file-1>"),
            Err(BookmarkImportError::InvalidJson)
        );
        assert_eq!(
            parse_chrome_bookmarks_json(br#"{"items":[]}"#),
            Err(BookmarkImportError::UnsupportedFormat)
        );
    }

    #[test]
    fn enforces_input_size_node_count_and_depth_limits() {
        assert_eq!(
            parse_chrome_bookmarks_json(&vec![b' '; MAX_BOOKMARK_FILE_BYTES + 1]),
            Err(BookmarkImportError::TooLarge)
        );
        let many = (0..MAX_NODES)
            .map(|i| link("x", &format!("https://site{i}.example/")))
            .collect::<Vec<_>>();
        assert_eq!(
            parse(json!({"roots":{"r":folder(many)}})),
            Err(BookmarkImportError::TooManyNodes)
        );

        let mut deep = link("deep", "https://example.com/");
        for i in 0..=MAX_DEPTH {
            deep = json!({"type":"folder", "name":format!("d{i}"), "children":[deep]});
        }
        assert_eq!(
            parse(json!({"roots":{"r":deep}})),
            Err(BookmarkImportError::TooDeep)
        );
    }

    #[test]
    fn title_and_url_lengths_are_bounded_without_rejecting_other_candidates() {
        let preview = parse(json!({"roots":{"r":folder(vec![
            link(&"x".repeat(MAX_TITLE_CHARS + 1), "https://title.example/"),
            link("too long", &format!("https://example.com/{}", "x".repeat(MAX_URL_CHARS))),
            link("valid", "https://valid.example/")
        ])}}))
        .unwrap();

        assert_eq!(preview.candidates.len(), 1);
        assert_eq!(preview.candidates[0].title, "valid");
        assert_eq!(preview.rejected.len(), 1);
        assert_eq!(preview.rejected[0].reason, BookmarkRejectReason::TooLong);
    }
}
