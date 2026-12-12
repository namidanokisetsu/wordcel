pub fn address(s: &str, default_port: u16) -> Option<(std::net::SocketAddr, ureq::http::Uri)> {
    if s.contains(['%', '\\', '?', '#', '@']) || s.chars().any(char::is_whitespace) {
        return None;
    }
    let uri = s.parse::<ureq::http::Uri>().ok()?;
    if uri.scheme_str() != Some("http") || uri.path().split('/').any(|p| matches!(p, "." | "..")) {
        return None;
    }
    let host = uri.host()?;
    let addr = if host.eq_ignore_ascii_case("localhost") {
        std::net::IpAddr::from([127, 0, 0, 1])
    } else {
        host.trim_matches(['[', ']']).parse().ok()?
    };
    let port = uri.port_u16().unwrap_or(default_port);
    let socket = std::net::SocketAddr::new(addr, port);
    if !addr.is_loopback()
        || port == 0
        || uri.authority()?.as_str().len()
            != host.len() + uri.port().map_or(0, |p| p.as_str().len() + 1)
    {
        return None;
    }
    Some((socket, uri))
}
