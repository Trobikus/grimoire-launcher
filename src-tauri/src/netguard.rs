//! Netzwerkschutz für den Cover-Import (GL-SEC-006): HTTPS, SSRF-Schutz, Redirect-Kontrolle,
//! Größenlimit, Formatprüfung anhand der Dateiinhalte.
//!
//! * Es werden nur öffentliche IP-Adressen kontaktiert. Der Hostname wird **selbst** aufgelöst, alle
//!   Adressen werden geprüft, und die Verbindung wird per `resolve()` an genau diese Adresse gebunden –
//!   damit kann eine zweite DNS-Antwort (DNS-Rebinding) das Ziel nicht mehr ändern.
//! * Weiterleitungen folgt ausschließlich dieses Modul (max. 3), jedes Ziel durchläuft dieselbe Prüfung.
//! * Eine Host-Allowlist gilt für Cover aus dem Katalog (`catalog.rs`). Für vom Nutzer eingegebene URLs
//!   ist eine Allowlist nicht praktikabel; dort gilt der IP-Schutz für beliebige öffentliche HTTPS-Hosts.
//!
//! Grenze: HTTP-Proxys auf dem Rechner des Nutzers würden die Verbindung selbst auflösen; `reqwest`
//! verwendet hier bewusst keinen Proxy (`no_proxy`), damit die Prüfung nicht umgangen werden kann.

use std::{
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
    time::Duration,
};

pub const MAX_IMAGE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 3;

#[derive(Debug, Clone, Copy)]
pub struct GuardPolicy {
    pub require_https: bool,
    pub allow_private_addresses: bool,
}

impl GuardPolicy {
    pub const STRICT: Self = Self {
        require_https: true,
        allow_private_addresses: false,
    };
}

/// Ist die Adresse global routbar (also kein lokales/internes Ziel)?
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_public_v4(mapped);
            }
            let seg = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || seg[0] & 0xfe00 == 0xfc00 // fc00::/7 Unique Local
                || seg[0] & 0xffc0 == 0xfe80 // fe80::/10 Link-Local
                || seg[0] & 0xffc0 == 0xfec0 // Site-Local (veraltet)
                || (seg[0] == 0x2001 && seg[1] == 0x0db8) // Dokumentation
                || (seg[0] == 0x0064 && seg[1] == 0xff9b) // NAT64: kann interne v4-Ziele tragen
                || seg[0] == 0x2002 // 6to4
                || v6 == Ipv6Addr::LOCALHOST)
        }
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || o[0] == 0 // 0.0.0.0/8
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15 Benchmark
        || o[0] >= 240) // reserviert
}

/// Prüft eine URL und löst den Host auf. Liefert die geprüfte URL samt der Adresse, an die verbunden wird.
pub fn resolve_checked(
    raw: &str,
    policy: GuardPolicy,
) -> Result<(reqwest::Url, SocketAddr), String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "Ungültige URL.".to_string())?;
    match url.scheme() {
        "https" => {}
        "http" if !policy.require_https => {}
        _ => return Err("Nur HTTPS-Adressen sind erlaubt.".into()),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URLs mit Zugangsdaten sind nicht erlaubt.".into());
    }
    let host = url
        .host_str()
        .ok_or("Die URL enthält keinen Host.")?
        .to_string();
    let port = url.port_or_known_default().ok_or("Ungültiger Port.")?;
    if policy.require_https && port != 443 {
        return Err("Nur der Standard-HTTPS-Port ist erlaubt.".into());
    }
    let addrs: Vec<SocketAddr> = match url.host() {
        Some(url::Host::Ipv4(ip)) => vec![SocketAddr::new(IpAddr::V4(ip), port)],
        Some(url::Host::Ipv6(ip)) => vec![SocketAddr::new(IpAddr::V6(ip), port)],
        _ => (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|e| format!("Host „{host}“ konnte nicht aufgelöst werden: {e}"))?
            .collect(),
    };
    if addrs.is_empty() {
        return Err(format!("Host „{host}“ konnte nicht aufgelöst werden."));
    }
    // Konservativ: Sobald **eine** Adresse intern ist, wird der Host abgelehnt.
    if !policy.allow_private_addresses && addrs.iter().any(|a| !is_public_ip(a.ip())) {
        return Err(
            "Die Adresse zeigt auf ein lokales oder internes Netzwerk und wird blockiert.".into(),
        );
    }
    Ok((url, addrs[0]))
}

/// Erkennt das Bildformat an den ersten Bytes. SVG (aktive Inhalte) wird bewusst nicht unterstützt.
pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.starts_with(b"BM") && bytes.len() > 26 {
        Some("bmp")
    } else {
        None
    }
}

/// Lädt ein Bild geschützt herunter und liefert Bytes plus erkannte Dateiendung.
pub fn fetch_image(raw_url: &str, policy: GuardPolicy) -> Result<(Vec<u8>, &'static str), String> {
    let mut current = raw_url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        let (url, addr) = resolve_checked(&current, policy)?;
        let host = url.host_str().unwrap_or_default().to_string();
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("Grimoire-Launcher/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .resolve(&host, addr)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| format!("HTTP-Client konnte nicht gestartet werden: {e}"))?;
        let response = client
            .get(url.clone())
            .send()
            .map_err(|e| format!("Cover konnte nicht heruntergeladen werden: {e}"))?;
        let status = response.status();
        if status.is_redirection() {
            if hop == MAX_REDIRECTS {
                return Err("Zu viele Weiterleitungen.".into());
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or("Weiterleitung ohne Ziel.")?;
            current = url
                .join(location)
                .map_err(|_| "Ungültiges Weiterleitungsziel.".to_string())?
                .to_string();
            continue;
        }
        if !status.is_success() {
            return Err(format!("Server antwortete mit Status {status}"));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_IMAGE_BYTES)
        {
            return Err("Das Bild ist zu groß (Limit 8 MiB).".into());
        }
        let mut bytes = Vec::new();
        response
            .take(MAX_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Bilddaten konnten nicht gelesen werden: {e}"))?;
        if bytes.len() as u64 > MAX_IMAGE_BYTES {
            return Err("Das Bild ist zu groß (Limit 8 MiB).".into());
        }
        let ext = sniff_image(&bytes)
            .ok_or("Die Datei ist kein unterstütztes Bild (PNG, JPEG, GIF, WebP, BMP).")?;
        return Ok((bytes, ext));
    }
    Err("Zu viele Weiterleitungen.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn internal_addresses_are_not_public() {
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "240.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "64:ff9b::7f00:1",
            "2001:db8::1",
        ] {
            assert!(!is_public_ip(ip(bad)), "{bad} muss blockiert werden");
        }
        for good in [
            "8.8.8.8",
            "1.1.1.1",
            "151.101.1.1",
            "2606:4700:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            assert!(is_public_ip(ip(good)), "{good} ist öffentlich");
        }
    }

    #[test]
    fn urls_to_internal_targets_are_rejected_before_any_connection() {
        for bad in [
            "http://example.com/a.png",
            "https://127.0.0.1/a.png",
            "https://[::1]/a.png",
            "https://localhost/a.png",
            "https://10.0.0.5/a.png",
            "https://169.254.169.254/latest/meta-data",
            "https://2130706433/a.png",   // 127.0.0.1 als Dezimalzahl
            "https://0x7f.0.0.1/a.png",   // Hex-Notation
            "https://017700000001/a.png", // Oktal
            "https://user:pw@example.com/a.png",
            "https://example.com:8443/a.png",
            "file:///etc/passwd",
            "ftp://example.com/a.png",
            "javascript:alert(1)",
            "nicht-eine-url",
        ] {
            assert!(
                resolve_checked(bad, GuardPolicy::STRICT).is_err(),
                "{bad} muss abgelehnt werden"
            );
        }
        // Ein IP-Literal einer öffentlichen Adresse wird ohne DNS akzeptiert.
        assert!(resolve_checked("https://8.8.8.8/a.png", GuardPolicy::STRICT).is_ok());
    }

    #[test]
    fn image_format_is_detected_from_content() {
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\nxxxx"), Some("png"));
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0, 0]), Some("jpg"));
        assert_eq!(sniff_image(b"GIF89a...."), Some("gif"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(
            sniff_image(&[
                b'B', b'M', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
                0, 0
            ]),
            Some("bmp")
        );
        assert_eq!(sniff_image(b"<svg onload=alert(1)>"), None);
        assert_eq!(sniff_image(b"<html>"), None);
        assert_eq!(sniff_image(b""), None);
    }

    /// Minimaler lokaler HTTP-Server, der für jede Verbindung genau eine vorbereitete Antwort sendet.
    fn serve(responses: Vec<Vec<u8>>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for resp in responses {
                let Ok((mut s, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = s.write_all(&resp);
            }
        });
        port
    }
    fn http(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut v = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n",
            body.len()
        )
        .into_bytes();
        v.extend_from_slice(body);
        v
    }
    const LOCAL: GuardPolicy = GuardPolicy {
        require_https: false,
        allow_private_addresses: true,
    };

    #[test]
    fn fetch_accepts_real_image_and_rejects_wrong_content_oversize_and_errors() {
        let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8; 64]].concat();
        let port = serve(vec![http("200 OK", "Content-Type: text/plain\r\n", &png)]);
        let (bytes, ext) = fetch_image(&format!("http://127.0.0.1:{port}/x.txt"), LOCAL).unwrap();
        assert_eq!(
            (ext, bytes.len()),
            ("png", png.len()),
            "Format zählt nach Inhalt, nicht nach Endung/Header"
        );

        let port = serve(vec![http(
            "200 OK",
            "Content-Type: image/png\r\n",
            b"<svg/>",
        )]);
        assert!(
            fetch_image(&format!("http://127.0.0.1:{port}/a.png"), LOCAL)
                .unwrap_err()
                .contains("kein unterstütztes Bild")
        );

        let big = vec![0x89u8; (MAX_IMAGE_BYTES + 10) as usize];
        let port = serve(vec![http("200 OK", "", &big)]);
        assert!(
            fetch_image(&format!("http://127.0.0.1:{port}/a.png"), LOCAL)
                .unwrap_err()
                .contains("zu groß")
        );

        let port = serve(vec![http("404 Not Found", "", b"")]);
        assert!(
            fetch_image(&format!("http://127.0.0.1:{port}/a.png"), LOCAL)
                .unwrap_err()
                .contains("404")
        );
    }

    #[test]
    fn redirects_are_followed_with_limit_and_rechecked() {
        let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8; 16]].concat();
        let a = serve(vec![http("200 OK", "", &png)]);
        let b = serve(vec![http(
            "302 Found",
            &format!("Location: http://127.0.0.1:{a}/final.png\r\n"),
            b"",
        )]);
        assert_eq!(
            fetch_image(&format!("http://127.0.0.1:{b}/r"), LOCAL)
                .unwrap()
                .1,
            "png"
        );

        // Endlosschleife: jede Antwort leitet weiter
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                while let Ok((mut s, _)) = l.accept() {
                    let mut buf = [0u8; 1024];
                    let _ = s.read(&mut buf);
                    let _ = s.write_all(&http(
                        "302 Found",
                        &format!("Location: http://127.0.0.1:{port}/n\r\n"),
                        b"",
                    ));
                }
            });
            port
        };
        assert!(
            fetch_image(&format!("http://127.0.0.1:{port}/n"), LOCAL)
                .unwrap_err()
                .contains("Weiterleitungen")
        );

        // Weiterleitung auf ein internes Ziel wird mit der strengen Richtlinie blockiert.
        let err = resolve_checked(
            "http://169.254.169.254/",
            GuardPolicy {
                require_https: false,
                allow_private_addresses: false,
            },
        )
        .unwrap_err();
        assert!(err.contains("blockiert"));
    }
}
