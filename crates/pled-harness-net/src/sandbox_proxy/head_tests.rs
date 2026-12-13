use super::head::*;

fn parse(text: &str) -> Result<Head, &'static str> {
    parse_head(text.as_bytes())
}

#[test]
fn connect_host_and_port() {
    let head = parse("CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n").unwrap();
    assert_eq!(
        head.target,
        Target::Tunnel {
            host: "example.com".into(),
            port: 443
        }
    );
    let head = parse("CONNECT [::1]:8443 HTTP/1.1\r\n\r\n").unwrap();
    assert_eq!(
        head.target,
        Target::Tunnel {
            host: "::1".into(),
            port: 8443
        }
    );
    assert!(parse("CONNECT example.com:abc HTTP/1.1\r\n\r\n").is_err());
    assert!(parse("CONNECT ::1:443 HTTP/1.1\r\n\r\n").is_err());
}

#[test]
fn absolute_form_is_rewritten_to_origin_form() {
    let head = parse(
        "GET http://example.com:8080/a/b?x=1 HTTP/1.1\r\nHost: evil.test\r\n\
         Proxy-Connection: keep-alive\r\nConnection: keep-alive\r\nAccept: */*\r\n\r\n",
    )
    .unwrap();
    let sent = String::from_utf8(forward_bytes(&head).unwrap()).unwrap();
    assert_eq!(
        sent,
        "GET /a/b?x=1 HTTP/1.1\r\nHost: example.com:8080\r\nConnection: close\r\nAccept: */*\r\n\r\n"
    );
}

#[test]
fn default_port_is_left_out_of_host() {
    let head = parse("GET http://example.com/ HTTP/1.0\r\n\r\n").unwrap();
    let sent = String::from_utf8(forward_bytes(&head).unwrap()).unwrap();
    assert!(sent.starts_with("GET / HTTP/1.1\r\nHost: example.com\r\n"));
}

#[test]
fn rejects_what_it_cannot_forward() {
    assert!(parse("GET /path HTTP/1.1\r\n\r\n").is_err(), "origin-form");
    assert!(parse("GET https://example.com/ HTTP/1.1\r\n\r\n").is_err());
    assert!(parse("GET http://example.com/ HTTP/2\r\n\r\n").is_err());
    assert!(parse("GARBAGE\r\n\r\n").is_err());
}

#[test]
fn head_end_finds_the_blank_line() {
    assert_eq!(head_end(b"A\r\n\r\nbody"), Some(5));
    assert_eq!(head_end(b"A\r\n"), None);
}
