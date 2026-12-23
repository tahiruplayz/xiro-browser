//! Tiny loopback HTTP server for deterministic tests. Chromium resolves
//! `localhost` and `*.localhost` to loopback itself, which gives the tests as
//! many distinct sites (and renderer processes) as they need.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream},
    time::Duration,
};

/// Fixed so that the `persist-verify` run uses the same origin.
pub const PORT: u16 = 47813;

pub fn start() -> Result<(), String> {
    let v4 = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)))
        .map_err(|e| format!("cannot listen on 127.0.0.1:{PORT}: {e}"))?;
    serve(v4);
    if let Ok(v6) = TcpListener::bind(SocketAddr::from((Ipv6Addr::LOCALHOST, PORT))) {
        serve(v6);
    }
    Ok(())
}

fn serve(listener: TcpListener) {
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || handle(stream));
        }
    });
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 2048];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(n) => request.extend_from_slice(&buffer[..n]),
        }
        // A TLS handshake (HTTPS-only upgrade): refuse it at once.
        if request.first() == Some(&0x16) || request.len() > 16 * 1024 {
            return;
        }
    }
    let request = String::from_utf8_lossy(&request);
    let mut lines = request.lines();
    let target = lines.next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
    let cookie = lines
        .find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("cookie")))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default();

    if target == "/slow-download" {
        return slow_download(&mut stream);
    }
    let response = respond(target, &cookie);
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

const SLOW_CHUNK: usize = 16 * 1024;
/// Served by `/slow-download`, in pieces over about six seconds, so that there
/// is time to pause it.
pub const SLOW_DOWNLOAD_SIZE: usize = 64 * SLOW_CHUNK;

fn slow_download(stream: &mut TcpStream) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {SLOW_DOWNLOAD_SIZE}\r\n\
         Content-Disposition: attachment; filename=\"slow.bin\"\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    for _ in 0..SLOW_DOWNLOAD_SIZE / SLOW_CHUNK {
        if stream.write_all(&[b'x'; SLOW_CHUNK]).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn respond(target: &str, cookie: &str) -> String {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let param = |name: &str| {
        query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == name)
            .map(|(_, v)| percent_decode(v))
    };
    match path {
        "/page" => ok(&page(&param("name").unwrap_or_else(|| "page".into())), &[]),
        "/cookies" => ok(
            &format!("<!doctype html><title>cookies</title><pre id=\"c\">{}</pre>", escape(cookie)),
            &[],
        ),
        "/login" => {
            // An HttpOnly session cookie (like a login) plus a persistent preference.
            let user = param("user").unwrap_or_else(|| "user".into());
            ok(
                "<!doctype html><title>login</title><p>signed in</p>",
                &[
                    format!("Set-Cookie: session={user}; Path=/; HttpOnly; SameSite=Lax"),
                    "Set-Cookie: pref=dark; Path=/; Max-Age=86400; SameSite=Lax".into(),
                ],
            )
        }
        "/set-cookie" => {
            let name = param("name").unwrap_or_else(|| "c".into());
            let value = param("value").unwrap_or_default();
            let mut header = format!("Set-Cookie: {name}={value}; Path=/; SameSite=Lax");
            if param("persist").as_deref() == Some("1") {
                header.push_str("; Max-Age=86400");
            }
            ok("<!doctype html><title>cookie-set</title><p>cookie set</p>", &[header])
        }
        "/redirect" => {
            let to = param("to").unwrap_or_else(|| "/page".into());
            format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        }
        "/slow" => {
            std::thread::sleep(Duration::from_secs(8));
            ok(&page("slow"), &[])
        }
        "/missing" => status("404 Not Found", "<!doctype html><title>missing</title><h1>404</h1>", &[]),
        "/download" => {
            let name = param("name").unwrap_or_else(|| "file.txt".into());
            status(
                "200 OK",
                DOWNLOAD_BODY,
                &[format!("Content-Disposition: attachment; filename=\"{name}\"")],
            )
        }
        "/words" => ok(
            "<!doctype html><title>words</title><body><p>apple banana Apple cherry apple</p></body>",
            &[],
        ),
        "/favicon.ico" => status("404 Not Found", "", &[]),
        _ => status("404 Not Found", "<!doctype html><title>unknown</title>", &[]),
    }
}

/// Served by `/download`.
pub const DOWNLOAD_BODY: &str = "XIRO self-test download\nline two\nline three\n";

fn ok(body: &str, headers: &[String]) -> String {
    status("200 OK", body, headers)
}

fn status(line: &str, body: &str, headers: &[String]) -> String {
    let extra: String = headers.iter().map(|h| format!("{h}\r\n")).collect();
    format!(
        "HTTP/1.1 {line}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n{extra}\r\n{body}",
        body.len()
    )
}

fn page(name: &str) -> String {
    let hue = name.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b))) % 360;
    let name = escape(name);
    format!(
        r#"<!doctype html><meta charset="utf-8"><title>{name}</title>
<body style="margin:0;font:18px sans-serif;background:#fff;color:#111;min-height:3000px">
<div style="background:hsl({hue},60%,38%);color:#fff;padding:28px;font-size:44px">{name}</div>
<div style="padding:16px">
<p>XIRO self-test page served from <b id="origin"></b></p>
<p><input id="field" autocomplete="off" placeholder="form field" style="font-size:18px;padding:6px"></p>
<p><a id="blank" href="/page?name={name}-blank" target="_blank">open in a new tab</a></p>
</div>
<script>
document.getElementById('origin').textContent = location.origin;
window.__loadId = Math.random().toString(36).slice(2);
window.__ticks = 0;
setInterval(() => window.__ticks++, 50);
window.addEventListener('message', (e) => {{ window.__msg = String(e.data); }});
</script>"#
    )
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
