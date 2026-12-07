//! Shared fixture for port-session tests (core and CLI). It compiles one
//! std-only program with rustc that acts as `t6-session` (server), `t6-client`
//! (client) and `t6-prepare verify` the way BO2Rust's launch contract does:
//! - verify checks the prepared folder's marker, then every product file and
//!   install file listed in `fixture-verify.tsv` (size and FNV-1a 64, a stand-in
//!   for the receipt's SHA-256) and prints a `t6-prepare-verify/v1` report;
//! - the server writes readiness and honours the shutdown file and token;
//! - each client reads its userinfo file and the launch file;
//! - `--protocol-version` prints `T6_PROTOCOL 43` (slice 2, JF2/JF3);
//! - the lobby server checks both secret files, listens on `--bind` (real loopback
//!   TCP), reports the bound address and admits a presented code that equals its
//!   `--join-token-file` (`OK <player>`, else `BAD <attempts left>`);
//! - `--identity-only true` writes `fixture-identity.json` and exits;
//! - the lobby host window reads both secret files and writes its connected marker,
//!   then obeys `bo2rust-client-control/v1` commands in `<session>/control/` (join a
//!   friend's fixture lobby over TCP with the command's code file, home, leave),
//!   writing `status-<seq>.json` and `current.json` (`.tmp` + rename); while it is in
//!   a friend's lobby it keeps that connection open, and when the friend's lobby
//!   server goes away (the connection drops) it returns to its own lobby by itself and
//!   rewrites `current.json` (`own`, the last command's seq), as the real window does
//!   (session-lifecycle.md L4);
//! - the lobby server keeps each admitted player's connection open until it exits;
//! - the joiner window presents its code file's code to the launch file's server
//!   and prints `CLIENT_JOIN FAILED <ID>[:<arg>]` or writes its connected marker,
//!   or follows `fixture-join-script.txt`.
//!
//! Behaviour comes from the words in `fixture-behavior.txt` in the prepared folder.
//! No real BO2Rust binary is built or run. This proves nosblox's plumbing, not
//! BO2Rust's behaviour.
#![allow(dead_code)]

use nosblox_core::{
    catalog::Package,
    ports::{
        secret,
        session::{self, Layout},
    },
    trust::TrustStore,
    util,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub const FIXTURE_SOURCE: &str = r#"
use std::{fs, io::{BufRead, BufReader, Write}, net::{SocketAddr, TcpListener, TcpStream}, path::{Path, PathBuf}, thread, time::Duration};
const MARKER: &[u8] = b"{\"schema\":\"t6-prepared-root/v1\"}\n";
const CROCKFORD: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
fn arg(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}
fn has(args: &[String], name: &str) -> bool { args.iter().any(|a| a == name) }
fn behaves(assets: &Path, what: &str) -> bool {
    fs::read_to_string(assets.join("fixture-behavior.txt")).unwrap_or_default().split_whitespace().any(|w| w == what)
}
fn requested(path: &Path, token: &str) -> bool {
    fs::read_to_string(path).map(|text| {
        text.contains("\"schema\":\"t6-session/shutdown-v1\"")
            && text.contains(&format!("\"token\":\"{token}\""))
    }).unwrap_or(false)
}
fn sleep() { thread::sleep(Duration::from_millis(20)); }
fn fnv(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes { hash ^= u64::from(*byte); hash = hash.wrapping_mul(0x100000001b3); }
    format!("{hash:016x}")
}
fn verify(args: &[String]) {
    let out = PathBuf::from(arg(args, "--out").unwrap());
    let game = PathBuf::from(arg(args, "--bo2-root").unwrap());
    let _ = fs::write("verify-args.txt", args.join("\n"));
    if behaves(&out, "verify-hang") { loop { sleep(); } }
    if behaves(&out, "verify-garbage") { println!("not a report"); std::process::exit(0); }
    if behaves(&out, "verify-flood") { for _ in 0..100_000 { println!("flooding stdout"); } std::process::exit(0); }
    if fs::read(out.join("t6-prepared-root.json")).ok().as_deref() != Some(MARKER) {
        println!("{{\"schema\":\"t6-prepare-verify/v1\",\"status\":\"invalid\",\"install\":\"not_checked\",\"unsupported\":[],\"mismatches\":[{{\"kind\":\"product\",\"path\":\"t6-prepared-root.json\",\"expected\":\"marker\",\"actual\":\"missing\"}}]}}");
        std::process::exit(1);
    }
    let list = fs::read_to_string(out.join("fixture-verify.tsv")).unwrap_or_default();
    let mut status = "complete".to_owned();
    let mut mismatches = vec![];
    for line in list.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[0] {
            "status" => status = parts[1].to_owned(),
            "p" | "i" => {
                let root = if parts[0] == "p" { &out } else { &game };
                let actual = fs::read(root.join(parts[1])).map(|bytes| format!("{}:{}", bytes.len(), fnv(&bytes))).unwrap_or_default();
                if actual != format!("{}:{}", parts[2], parts[3]) {
                    let kind = if parts[0] == "p" { "product" } else { "install" };
                    mismatches.push(format!("{{\"kind\":\"{kind}\",\"path\":\"{}\",\"expected\":\"x\",\"actual\":\"y\"}}", parts[1]));
                }
            }
            _ => {}
        }
    }
    println!("{{\"schema\":\"t6-prepare-verify/v1\",\"status\":\"{status}\",\"install\":\"checked\",\"unsupported\":[{}],\"mismatches\":[{}]}}",
        if status == "incomplete" { "\"fx.unsupported\"" } else { "" }, mismatches.join(","));
    let code = if !mismatches.is_empty() { 1 } else if status == "incomplete" { 3 } else { 0 };
    std::process::exit(code);
}
/// `t6-client --protocol-version`; its working folder is the session folder.
fn probe() {
    let assets = std::env::current_dir().unwrap().parent().unwrap().parent().unwrap().join("assets");
    if behaves(&assets, "probe-hang") { loop { sleep(); } }
    if behaves(&assets, "probe-garbage") { println!("protocol 43"); std::process::exit(0); }
    if behaves(&assets, "probe-fail") { println!("T6_PROTOCOL 43"); std::process::exit(1); }
    println!("T6_PROTOCOL {}", if behaves(&assets, "probe-44") { 44 } else { 43 });
}
fn canonical_code(text: &str) -> bool { text.len() == 20 && text.chars().all(|c| CROCKFORD.contains(c)) }
fn identity(args: &[String], assets: &Path, out: &Path) {
    let session = out.parent().unwrap();
    fs::write(session.join("identity-args.txt"), args.join("\n")).unwrap();
    println!("fixture identity stdout");
    if behaves(assets, "identity-hang") { loop { sleep(); } }
    if behaves(assets, "identity-exit-2") { std::process::exit(2); }
    if behaves(assets, "identity-garbage") {
        fs::write(out, b"{\"schema\":\"t6-session/identity-v1\",\"baseline\":7}").unwrap();
        std::process::exit(0);
    }
    fs::write(out, fs::read(assets.join("fixture-identity.json")).unwrap()).unwrap();
    println!("IDENTITY_ONLY written");
}
fn server(args: &[String]) {
    let profile = PathBuf::from(arg(args, "--profile").unwrap());
    let assets = profile.parent().unwrap().parent().unwrap().to_owned();
    let ready = PathBuf::from(arg(args, "--ready").unwrap());
    if has(args, "--identity-only") { return identity(args, &assets, &ready); }
    let shutdown = PathBuf::from(arg(args, "--shutdown").unwrap());
    let token = arg(args, "--shutdown-token").unwrap();
    let session = ready.parent().unwrap().to_owned();
    fs::write(session.join("server-args.txt"), args.join("\n")).unwrap();
    let keys: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    fs::write(session.join("server-env.txt"), keys.join("\n")).unwrap();
    fs::write(session.join("server-cwd.txt"), std::env::current_dir().unwrap().to_string_lossy().as_bytes()).unwrap();
    fs::write(session.join("server-exe.txt"), std::env::current_exe().unwrap().to_string_lossy().as_bytes()).unwrap();
    println!("fixture server stdout");
    eprintln!("fixture server stderr");
    if shutdown.exists() { std::process::exit(9); }
    if behaves(&assets, "crash") { std::process::exit(3); }
    if behaves(&assets, "timeout") {
        loop { if requested(&shutdown, &token) { std::process::exit(0); } sleep(); }
    }
    let mut doc = fs::read_to_string(assets.join("fixture-ready.json")).unwrap();
    let mut lobby = None;
    if has(args, "--lobby") {
        // JF2 step 2: both secret files exist, well formed, before the server starts.
        let code = fs::read_to_string(arg(args, "--join-token-file").unwrap()).unwrap_or_else(|_| std::process::exit(11));
        let host = fs::read_to_string(arg(args, "--lobby-host-token-file").unwrap()).unwrap_or_else(|_| std::process::exit(12));
        if !canonical_code(code.trim()) || host.trim().len() != 32 || !host.trim().bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
            std::process::exit(13);
        }
        fs::write(session.join("server-tokens-ok"), b"1").unwrap();
        let listener = TcpListener::bind(arg(args, "--bind").unwrap()).unwrap();
        listener.set_nonblocking(true).unwrap();
        let bound = listener.local_addr().unwrap();
        let reported = if behaves(&assets, "ready-wrong-ip") {
            format!("10.9.9.9:{}", bound.port())
        } else if behaves(&assets, "ready-port-0") {
            format!("{}:0", bound.ip())
        } else {
            bound.to_string()
        };
        doc = doc.replace("\"address\":\"127.0.0.1:47123\"", &format!("\"address\":\"{reported}\""));
        // A real lobby server with class weapons reports these held kinds (BO2Rust d60deaa7).
        doc = doc.replace("\"baseline\":{", "\"baseline\":{\"held\":[\"death_machine\",\"war_machine\"],");
        lobby = Some((listener, code.trim().to_owned()));
    }
    // Unix tests: the client output changes after the session host hashed it.
    if behaves(&assets, "server-changes-client") {
        let client = std::env::current_exe().unwrap().with_file_name(format!("t6-client{}", std::env::consts::EXE_SUFFIX));
        fs::OpenOptions::new().append(true).open(client).unwrap().write_all(&[1]).unwrap();
    }
    // Unix tests: the same size and modification time, another last byte.
    if behaves(&assets, "server-rewrites-client-in-place") {
        use std::io::{Read, Seek, SeekFrom};
        let client = std::env::current_exe().unwrap().with_file_name(format!("t6-client{}", std::env::consts::EXE_SUFFIX));
        let modified = fs::metadata(&client).unwrap().modified().unwrap();
        let mut file = fs::OpenOptions::new().read(true).write(true).open(&client).unwrap();
        let mut last = [0u8];
        file.seek(SeekFrom::End(-1)).unwrap();
        file.read_exact(&mut last).unwrap();
        file.seek(SeekFrom::End(-1)).unwrap();
        file.write_all(&[last[0] ^ 1]).unwrap();
        file.set_modified(modified).unwrap();
    }
    let doc = doc.into_bytes();
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&ready).unwrap();
    if behaves(&assets, "partial") {
        file.write_all(&doc[..doc.len() / 2]).unwrap();
        file.flush().unwrap();
        thread::sleep(Duration::from_millis(500));
        file.write_all(&doc[doc.len() / 2..]).unwrap();
    } else {
        file.write_all(&doc).unwrap();
    }
    drop(file);
    if behaves(&assets, "crash-after-ready") {
        thread::sleep(Duration::from_millis(300));
        std::process::exit(4);
    }
    let mut beat = 0u64;
    let mut failures = 0u32;
    let mut admitted = 0u32;
    // Admitted players stay connected until this server exits (their windows see it go).
    let mut players: Vec<TcpStream> = vec![];
    loop {
        if !behaves(&assets, "ignore-shutdown") && requested(&shutdown, &token) {
            fs::write(session.join("server-stopped"), b"orderly").unwrap();
            std::process::exit(0);
        }
        if let Some((listener, code)) = &lobby {
            if let Ok((stream, _)) = listener.accept() {
                players.extend(admit(stream, code, &mut failures, &mut admitted));
            }
        }
        beat += 1;
        let _ = fs::write(session.join("server-alive"), beat.to_string());
        sleep();
    }
}
/// The fake lobby's Hello: one line with the presented code, one reply line. An
/// admitted player's connection is returned, to be held open.
fn admit(stream: TcpStream, code: &str, failures: &mut u32, admitted: &mut u32) -> Option<TcpStream> {
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut line = String::new();
    let _ = BufReader::new(&stream).read_line(&mut line);
    let mut stream = stream;
    if line.trim() == code {
        *admitted += 1;
        let _ = writeln!(stream, "OK {admitted}");
        Some(stream)
    } else {
        *failures += 1;
        let _ = writeln!(stream, "BAD {}", 20u32.saturating_sub(*failures));
        None
    }
}
fn field(text: &str, key: &str) -> String {
    let start = text.find(&format!("\"{key}\"")).unwrap() + key.len() + 2;
    let rest = &text[start..];
    let open = rest.find('"').unwrap() + 1;
    let close = rest[open..].find('"').unwrap() + open;
    rest[open..close].replace("\\\\", "\\")
}
fn marker(path: &str, player: u32, server: &str) {
    fs::write(path, format!("{{\"schema\":\"t6-client/connected-v1\",\"player\":{player},\"server\":\"{server}\",\"baseline\":{{}}}}")).unwrap();
}
fn client(args: &[String]) {
    let launch = PathBuf::from(arg(args, "--launch").unwrap());
    let session = launch.parent().unwrap().to_owned();
    let userinfo = match fs::read_to_string(arg(args, "--userinfo-file").unwrap()) {
        Ok(text) => text,
        Err(_) => std::process::exit(7),
    };
    let text = fs::read_to_string(&launch).unwrap();
    let profile = PathBuf::from(field(&text, "authority_profile_path"));
    let assets = profile.parent().unwrap().parent().unwrap().to_owned();
    fs::write(session.join(format!("client-{}.seen.json", std::process::id())), &text).unwrap();
    fs::write(session.join(format!("client-{}.userinfo.txt", std::process::id())), &userinfo).unwrap();
    println!("fixture client stdout");
    if has(args, "--join-only") { return joiner(args, &text, &assets, &session); }
    if has(args, "--lobby-host-token-file") { return lobby_window(args, &text, &assets, &session); }
    if behaves(&assets, "client-crash") { std::process::exit(5); }
    // Unix tests: a child that only a signal to the window's process group reaches.
    if behaves(&assets, "grandchild") {
        let child = std::process::Command::new("/bin/sleep").arg("600").spawn().unwrap();
        fs::write(session.join(format!("client-{}.grandchild", std::process::id())), child.id().to_string()).unwrap();
    }
    loop {
        if session.join("server-stopped").exists() { server_stopped(); }
        sleep();
    }
}
/// A window whose server stopped exits 0. On Unix `stop` sends `SIGTERM` right after
/// its shutdown request; waiting for it keeps the exit code (143) from depending on
/// which arrives first, and an exit 0 still shows a window `stop` never signalled.
fn server_stopped() -> ! {
    if cfg!(unix) { thread::sleep(Duration::from_secs(3)); }
    std::process::exit(0)
}
/// The lobby host's one window: it reads both secret files, then (as the real window
/// does once the player opens CUSTOM GAMES) writes its connected marker.
fn lobby_window(args: &[String], text: &str, assets: &Path, session: &Path) {
    let code = fs::read_to_string(arg(args, "--join-code-file").unwrap()).unwrap_or_else(|_| std::process::exit(11));
    fs::read_to_string(arg(args, "--lobby-host-token-file").unwrap()).unwrap_or_else(|_| std::process::exit(12));
    fs::write(session.join("host-window-args.txt"), args.join("\n")).unwrap();
    if behaves(assets, "client-leak-code") { println!("joining with {}", code.trim()); }
    thread::sleep(Duration::from_millis(200));
    let server = if behaves(assets, "host-marker-other") { "10.1.1.1:1".to_owned() } else { field(text, "server") };
    // Like the real window left on its main menu: it never sees its server stop and
    // ends only when its window is asked to close. The window exists before the marker.
    if behaves(assets, "menu-window") {
        std::process::exit(menu::run_until_closed(|| marker(&arg(args, "--connected").unwrap(), 0, &server)));
    }
    marker(&arg(args, "--connected").unwrap(), 0, &server);
    if behaves(assets, "host-window-close") { thread::sleep(Duration::from_millis(300)); std::process::exit(0); }
    let control = session.join("control");
    let mut last = 0u32;
    let mut last_press = 0u32;
    // The connection to a friend's lobby while the window is there.
    let mut remote: Option<TcpStream> = None;
    loop {
        if session.join("server-stopped").exists() { server_stopped(); }
        if !behaves(assets, "control-ignore") { last = obey(&control, &server, assets, session, last, &mut remote); }
        if let Ok(press) = fs::read_to_string(session.join("fixture-invite-press.txt")) {
            let mut parts = press.split_whitespace();
            if let (Some(seq), Some(invite), Some(answer)) = (parts.next().and_then(|p| p.parse::<u32>().ok()), parts.next(), parts.next()) {
                if seq > last_press && matches!(answer, "join" | "dismiss") && fs::read_to_string(control.join("invites.json")).is_ok_and(|text| text.contains(&format!("\"id\":\"{invite}\""))) {
                    put(&control.join(format!("answer-{seq}.json")), &format!("{{\"schema\":\"bo2rust-client-invite-answer/v1\",\"seq\":{seq},\"invite\":\"{invite}\",\"answer\":\"{answer}\"}}"));
                    last_press = seq;
                }
            }
        }
        if remote.as_ref().is_some_and(dropped) {
            // L4: the friend's lobby ended; the game takes the window home by itself.
            remote = None;
            eprintln!("DIAG {{\"comp\":\"bo2rust-client\",\"ev\":\"client.remote_lost\",\"step\":\"home\"}}");
            current(&control, "own", Some(&server), Some(0), last);
        }
        sleep();
    }
}
/// True once the friend's lobby server closed or reset the connection.
fn dropped(stream: &TcpStream) -> bool {
    let mut byte = [0u8; 1];
    match stream.peek(&mut byte) {
        Ok(0) => true,
        Ok(_) => false,
        Err(error) => !matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted),
    }
}
fn opt(text: &str, key: &str) -> Option<String> {
    let start = text.find(&format!("\"{key}\""))? + key.len() + 2;
    let rest = text[start..].trim_start().strip_prefix(':')?.trim_start();
    if let Some(quoted) = rest.strip_prefix('"') { return Some(quoted[..quoted.find('"')?].to_owned()); }
    Some(rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect())
}
fn js(value: Option<&str>) -> String { value.map_or("null".to_owned(), |v| format!("\"{v}\"")) }
fn put(path: &Path, text: &str) {
    let temp = PathBuf::from(format!("{}.tmp", path.display()));
    fs::write(&temp, text).unwrap();
    fs::rename(&temp, path).unwrap();
}
fn status(control: &Path, seq: u32, state: &str, server: Option<&str>, own: Option<bool>, player: Option<u32>, error: Option<&str>) {
    let own = own.map_or("null".to_owned(), |own| own.to_string());
    let player = player.map_or("null".to_owned(), |player| player.to_string());
    put(&control.join(format!("status-{seq}.json")), &format!("{{\"schema\":\"bo2rust-client-control-status/v1\",\"seq\":{seq},\"state\":\"{state}\",\"server\":{},\"own\":{own},\"player\":{player},\"error\":{}}}", js(server), js(error)));
}
fn current(control: &Path, state: &str, server: Option<&str>, player: Option<u32>, seq: u32) {
    let player = player.map_or("null".to_owned(), |player| player.to_string());
    put(&control.join("current.json"), &format!("{{\"schema\":\"bo2rust-client-control-current/v1\",\"state\":\"{state}\",\"server\":{},\"player\":{player},\"last_seq\":{seq}}}", js(server)));
}
/// One look at the control folder: only the highest new command runs, the skipped
/// ones read `superseded`. Writes `fixture-control-pid.txt` with this window's pid.
fn obey(control: &Path, own: &str, assets: &Path, session: &Path, last: u32, remote: &mut Option<TcpStream>) -> u32 {
    let Ok(entries) = fs::read_dir(control) else { return last };
    let mut pending: Vec<u32> = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        name.strip_prefix("cmd-")?.strip_suffix(".json")?.parse().ok()
    }).filter(|seq| *seq > last).collect();
    pending.sort();
    let Some(&seq) = pending.last() else { return last };
    for skipped in &pending[..pending.len() - 1] { status(control, *skipped, "superseded", None, None, None, None); }
    fs::write(session.join("fixture-control-pid.txt"), std::process::id().to_string()).unwrap();
    let text = fs::read_to_string(control.join(format!("cmd-{seq}.json"))).unwrap_or_default();
    if !text.contains("\"schema\":\"bo2rust-client-control/v1\"") || opt(&text, "seq").as_deref() != Some(seq.to_string().as_str()) {
        status(control, seq, "failed", None, None, None, Some("BAD_COMMAND: unknown schema"));
        return seq;
    }
    match opt(&text, "op").as_deref() {
        Some("join") => {
            let server = opt(&text, "server").unwrap_or_default();
            status(control, seq, "connecting", Some(&server), Some(false), None, None);
            if behaves(assets, "control-slow") { thread::sleep(Duration::from_millis(400)); }
            let name = opt(&text, "code_file").unwrap_or_default();
            if name.contains('/') || name.contains('\\') || !name.starts_with("join-") {
                status(control, seq, "failed", Some(&server), Some(false), None, Some("BAD_COMMAND: code_file"));
                return seq;
            }
            let code = match fs::read_to_string(control.join(&name)) {
                Ok(code) if canonical_code(code.trim()) => code.trim().to_owned(),
                _ => { status(control, seq, "failed", Some(&server), Some(false), None, Some("CODE_FILE_UNREADABLE: gone")); return seq; }
            };
            if behaves(assets, "control-leak-code") { fs::write(session.join("client-leak.txt"), format!("dialed with {code}")).unwrap(); }
            if behaves(assets, "control-full-lobby") {
                status(control, seq, "failed", Some(&server), Some(false), None, Some("LOBBY_FULL: 8 of 8 seats"));
                return seq;
            }
            // The old client's stderr must never decide a command's failure.
            if behaves(assets, "control-no-route") {
                eprintln!("CLIENT_JOIN detail: session I/O: No route to host (os error 65)");
                status(control, seq, "failed", Some(&server), Some(false), None, Some("INTERNAL: the client could not run the command"));
                return seq;
            }
            if behaves(assets, "control-route-typed") || behaves(assets, "control-route-typed-slow") {
                let ms = if behaves(assets, "control-route-typed-slow") { 1000 } else { 999 };
                // A stale diagnostic cannot override the command's typed result.
                eprintln!("CLIENT_JOIN detail: session I/O: No route to host (os error 65)");
                put(&control.join(format!("status-{seq}.json")), &format!("{{\"schema\":\"bo2rust-client-control-status/v1\",\"seq\":{seq},\"state\":\"failed\",\"server\":{},\"own\":false,\"error\":\"INTERNAL\",\"os_error\":65,\"ms\":{ms}}}", js(Some(&server))));
                return seq;
            }
            let address: SocketAddr = match server.parse() { Ok(address) => address, Err(_) => { status(control, seq, "failed", None, Some(false), None, Some("BAD_COMMAND: server")); return seq; } };
            let stream = match TcpStream::connect_timeout(&address, Duration::from_secs(3)) {
                Ok(stream) => stream,
                Err(_) => { status(control, seq, "failed", Some(&server), Some(false), None, Some(&format!("HOST_UNREACHABLE: {code} no answer"))); return seq; }
            };
            stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut writer = stream.try_clone().unwrap();
            writeln!(writer, "{code}").unwrap();
            let mut reply = String::new();
            let _ = BufReader::new(&stream).read_line(&mut reply);
            match reply.trim().strip_prefix("OK ").and_then(|player| player.parse::<u32>().ok()) {
                Some(player) => {
                    stream.set_nonblocking(true).unwrap();
                    *remote = Some(stream);
                    current(control, "remote", Some(&server), Some(player), seq);
                    status(control, seq, "admitted", Some(&server), Some(false), Some(player), None);
                }
                None => status(control, seq, "failed", Some(&server), Some(false), None, Some("JOIN_CODE_REJECTED: refused")),
            }
        }
        Some("home") => {
            *remote = None;
            current(control, "own", Some(own), Some(0), seq);
            status(control, seq, "admitted", Some(own), Some(true), Some(0), None);
        }
        Some("leave") => {
            *remote = None;
            current(control, "menu", None, None, seq);
            status(control, seq, "left", None, None, None, None);
        }
        _ => status(control, seq, "failed", None, None, None, Some("BAD_COMMAND: op")),
    }
    seq
}
/// A real top-level window with a message loop (user32 through raw FFI; std only).
#[cfg(windows)]
mod menu {
    use std::{ffi::c_void, ptr::null_mut};
    type Hwnd = *mut c_void;
    #[repr(C)]
    struct WndClass { style: u32, proc_: unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize, class_extra: i32, window_extra: i32, instance: *mut c_void, icon: *mut c_void, cursor: *mut c_void, brush: *mut c_void, menu: *const u16, name: *const u16 }
    #[repr(C)]
    struct Msg { hwnd: Hwnd, message: u32, wparam: usize, lparam: isize, time: u32, point: [i32; 2] }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(class: *const WndClass) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: *mut c_void, instance: *mut c_void, param: *mut c_void) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
    }
    #[link(name = "kernel32")]
    extern "system" { fn GetModuleHandleW(name: *const u16) -> *mut c_void; }
    unsafe extern "system" fn window_proc(hwnd: Hwnd, message: u32, wparam: usize, lparam: isize) -> isize {
        // WM_DESTROY follows the default WM_CLOSE handling (DestroyWindow).
        if message == 0x0002 { PostQuitMessage(0); return 0; }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
    pub fn run_until_closed(ready: impl FnOnce()) -> i32 {
        let name: Vec<u16> = "nosbloxFixtureMenu\0".encode_utf16().collect();
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = WndClass { style: 0, proc_: window_proc, class_extra: 0, window_extra: 0, instance, icon: null_mut(), cursor: null_mut(), brush: null_mut(), menu: std::ptr::null(), name: name.as_ptr() };
            if RegisterClassW(&class) == 0 { return 21; }
            // WS_OVERLAPPEDWINDOW | WS_VISIBLE, small and off to the side.
            let hwnd = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0x10CF_0000, 0, 0, 160, 90, null_mut(), null_mut(), instance, null_mut());
            if hwnd.is_null() { return 22; }
            ready();
            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            msg.wparam as i32
        }
    }
}
/// On Unix a window's close request is `SIGTERM`, whose default action ends the
/// process; this stand-in just waits for it.
#[cfg(not(windows))]
mod menu {
    pub fn run_until_closed(ready: impl FnOnce()) -> i32 {
        ready();
        loop { std::thread::sleep(std::time::Duration::from_millis(20)); }
    }
}
/// The joiner's window: `fixture-join-script.txt` in its prepared folder scripts its
/// stdout, marker and exit; otherwise it joins the launch file's server over TCP
/// with the code file's code, as `--join-on-start` does.
fn joiner(args: &[String], text: &str, assets: &Path, session: &Path) {
    let code = fs::read_to_string(arg(args, "--join-code-file").unwrap()).unwrap_or_else(|_| std::process::exit(11));
    let code = code.trim().to_owned();
    if !has(args, "--join-on-start") || has(args, "--lobby-host-token-file") { std::process::exit(14); }
    fs::write(session.join("joiner-args.txt"), args.join("\n")).unwrap();
    let server = field(text, "server");
    let connected = arg(args, "--connected").unwrap();
    if let Ok(script) = fs::read(assets.join("fixture-join-script.txt")) {
        let mut out = std::io::stdout();
        for line in script.split(|b| *b == b'\n') {
            if let Some(rest) = line.strip_prefix(b"print ") {
                out.write_all(rest).unwrap();
                out.write_all(b"\n").unwrap();
                out.flush().unwrap();
            } else if line == b"print-code" {
                println!("CLIENT_JOIN FAILED BAD_CODE:{code}");
            } else if line == b"marker" {
                marker(&connected, 1, &server);
            } else if line == b"marker-other" {
                marker(&connected, 1, "10.1.1.1:1");
            } else if let Some(ms) = line.strip_prefix(b"sleep ") {
                thread::sleep(Duration::from_millis(String::from_utf8_lossy(ms).parse().unwrap()));
            } else if let Some(code) = line.strip_prefix(b"exit ") {
                std::process::exit(String::from_utf8_lossy(code).parse().unwrap());
            } else if line == b"wait" {
                loop { sleep(); }
            }
        }
        std::process::exit(0);
    }
    let address: SocketAddr = server.parse().unwrap();
    let stream = match TcpStream::connect_timeout(&address, Duration::from_secs(5)) {
        Ok(stream) => stream,
        Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => fail("HOST_NOT_RUNNING"),
        Err(_) => fail("HOST_UNREACHABLE"),
    };
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut writer = stream.try_clone().unwrap();
    writeln!(writer, "{code}").unwrap();
    let mut reply = String::new();
    let _ = BufReader::new(&stream).read_line(&mut reply);
    let reply = reply.trim().to_owned();
    if let Some(player) = reply.strip_prefix("OK ") {
        marker(&connected, player.parse().unwrap(), &server);
        loop { sleep(); }
    }
    match reply.strip_prefix("BAD ") {
        Some(left) => fail(&format!("BAD_CODE:{left}")),
        None => fail("HOST_LEFT"),
    }
}
fn fail(status: &str) -> ! {
    println!("CLIENT_JOIN FAILED {status}");
    // The player reads J1, then closes the window.
    thread::sleep(Duration::from_millis(200));
    std::process::exit(0);
}
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("verify") => verify(&args),
        Some("server") => server(&args),
        Some("--protocol-version") if args.len() == 1 => probe(),
        _ => client(&args),
    }
}
"#;

/// Compiled once per test binary; the build folder is removed at once.
pub fn fixture_bytes() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("nosblox-port-fixture-{}", util::unique_id()));
        fs::create_dir(&dir).unwrap();
        let source = dir.join("fixture.rs");
        let exe = dir.join("fixture.exe");
        fs::write(&source, FIXTURE_SOURCE).unwrap();
        let output = Command::new("rustc")
            .args(["--edition=2021", "--crate-name=port_session_fixture", "-O"])
            .arg(&source)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let bytes = fs::read(&exe).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        bytes
    })
}

pub fn package() -> Package {
    Package::from_value(
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap(),
    )
    .unwrap()
}

/// The manifest's outputs as this platform names them (`Package::from_value`).
#[cfg(windows)]
pub const OUTPUTS: [&str; 3] = [
    "release/t6-session.exe",
    "release/t6-client.exe",
    "release/t6-prepare.exe",
];
#[cfg(not(windows))]
pub const OUTPUTS: [&str; 3] = [
    "release/t6-session",
    "release/t6-client",
    "release/t6-prepare",
];
/// The temp folder without links: on macOS it is below `/var`, a link to
/// `/private/var`, and nosblox refuses linked folders. Windows keeps TEMP as is:
/// its canonical form is a `\\?\` path, which Steam roots refuse.
pub fn temp_root() -> PathBuf {
    if cfg!(unix) {
        std::env::temp_dir().canonicalize().unwrap()
    } else {
        std::env::temp_dir()
    }
}

/// A game window's exit code after `stop`. On Windows it is the fixture's own
/// (`windows`): it exits by itself, on `WM_CLOSE`, or when the Job ends. On Unix the
/// close request is `SIGTERM`, which ends every window at once (128 + 15).
pub fn stopped_window(windows: u32) -> u32 {
    if cfg!(windows) { windows } else { 143 }
}

/// Unix runs a file only with its execute bits; cargo's outputs have them.
pub fn executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// An output file name as this platform spells it.
pub fn exe_name(stem: &str) -> String {
    format!("{stem}{}", std::env::consts::EXE_SUFFIX)
}
pub const MARKER: &[u8] = b"{\"schema\":\"t6-prepared-root/v1\"}\n";
pub const TRANSFORM: &[u8] = br#"{"schema":"fixture-transform","scale":1}"#;

pub fn profile_bytes() -> Vec<u8> {
    format!(
        r#"{{"schema":"fixture-profile","tick_duration_us":20000,"coordinate_transform_sha256":"{}"}}"#,
        util::sha256(TRANSFORM)
    )
    .into_bytes()
}

/// Synthetic product files of the fixture prepared folder.
pub fn products() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("mp_raid/profile.json", profile_bytes()),
        ("mp_raid/transform.json", TRANSFORM.to_vec()),
        ("mp_raid/scene.json", b"synthetic scene".to_vec()),
        (
            "mp_raid/match-start-restrictions.json",
            b"synthetic restrictions".to_vec(),
        ),
    ]
}

/// FNV-1a 64 as the fake verify computes it.
pub fn fnv(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

/// The P1 world of BO2Rust `t6-prepare` (`recipe.rs` `launch()`), as a receipt holds it.
pub fn world() -> Vec<String> {
    words(
        "--profile {prepared}/mp_raid/profile.json --transform {prepared}/mp_raid/transform.json --bo2-root {game} --brush-mask 8454161 --triangles true --body-bo2-root {game} --spawn-bo2-root {game} --script-shadow-bo2-root {game} --script-shadow-report {session}/script-shadow.json --asset-cache-root {prepared}/cache/zone-install --startup-cache-root {prepared}/cache/startup --match-start-restrictions {prepared}/mp_raid/match-start-restrictions.json --weapon-bo2-root {game} --weapon-report {session}/weapon-definition.json --secondary fiveseven_mp --admission-bound-ms 120000",
    )
}

/// `launch.roles` exactly as BO2Rust's `recipe.rs` writes them.
pub fn recipe_roles() -> serde_json::Value {
    let world = world().join(" ");
    let server = |tail: &str| serde_json::json!({"exe": "t6-session", "argv": words(&format!("server {world} {tail}"))});
    let client = |args: &str| serde_json::json!({"exe": "t6-client", "argv": words(args)});
    serde_json::json!({
        "server_barrier": server("--wait-clients 2 --ready {session}/server-ready.json --shutdown {session}/shutdown.json --shutdown-token {shutdown_token}"),
        "server_lobby_host": server("--wait-clients 0 --lobby tdm --lobby-host-token-file {session}/lobby-host.token --join-token-file {session}/join-code.token --bind {bind} --ready {session}/server-ready.json --shutdown {session}/shutdown.json --shutdown-token {shutdown_token}"),
        "server_identity_only": server("--identity-only true --ready {session}/identity.json"),
        "joiner_preflight": client("--protocol-version"),
        "client_barrier": client("--launch {session}/client-launch.json --userinfo-file {session}/client-{slot}-userinfo.json --connected {session}/client-{slot}-connected.json"),
        "client_lobby_host": client("--launch {session}/client-launch.json --userinfo-file {session}/client-a-userinfo.json --connected {session}/client-a-connected.json --frontend --join-code-file {session}/join-code.token --lobby-host-token-file {session}/lobby-host.token"),
        "client_joiner": client("--launch {session}/client-launch.json --userinfo-file {session}/client-a-userinfo.json --frontend --join-only --join-code-file {session}/join-code.token --join-on-start --connected {session}/client-join-connected.json"),
    })
}

/// launcher-prepare §5 item 5 static members, as the receipt holds them.
pub fn client_launch() -> serde_json::Value {
    serde_json::json!({
        "schema": "t6-mp-client-launch/v1",
        "render_scene_path": "{prepared}/mp_raid/scene.json",
        "render_scene_format": "gfx-textured",
        "coordinate_transform_path": "{prepared}/mp_raid/transform.json",
        "authority_profile_path": "{prepared}/mp_raid/profile.json",
        "weapon_source": {"kind": "zone_install", "cache_root": "{prepared}/cache/zone-install"},
        "width": 960, "height": 540, "fov": 51.07719347, "near": 0.5, "far": 100000,
        "prepared_assets": {"root": "{prepared}", "bo2_root": "{game}"}
    })
}

fn file_record(path: &str, bytes: &[u8]) -> serde_json::Value {
    serde_json::json!({"path": path, "size": bytes.len(), "sha256": util::sha256(bytes)})
}

/// The synthetic Black Ops 2 files every [`Setup`] game folder holds.
pub const GAME_FILES: [(&str, &[u8]); 2] = [
    ("zone/all/common_mp.ff", b"synthetic common"),
    ("zone/all/mp_raid.ff", b"synthetic raid"),
];

/// A seeded, complete `t6-prepared-assets/v1` receipt for [`GAME_FILES`].
pub fn receipt() -> serde_json::Value {
    let products: Vec<_> = products()
        .iter()
        .map(|(path, bytes)| {
            serde_json::json!({
                "id": format!("fx.{path}"), "status": "hit", "label": "seeded", "key": "a".repeat(64),
                "sources": [], "files": [file_record(path, bytes)], "error": null
            })
        })
        .collect();
    let refs: Vec<_> = GAME_FILES
        .iter()
        .map(|(path, bytes)| {
            let mut record = file_record(path, bytes);
            record["use"] = "source".into();
            record
        })
        .collect();
    serde_json::json!({
        "schema": "t6-prepared-assets/v1",
        "map": "mp_raid",
        "status": "complete",
        "seeded": true,
        "tool": {"name": "t6-prepare", "version": "0.1.0", "exe_sha256": "b".repeat(64)},
        "install": {"root": "C:\\Preparing PC\\Black Ops II", "refs": refs},
        "products": products,
        "dropped": [{"id": "client.skate_board", "reason": "fixture", "default_changed": false, "gap": "fixture"}],
        "runtime_caches": ["cache/zone-install", "cache/startup"],
        "launch": {"world": world(), "roles": recipe_roles(), "client_launch": client_launch()},
        "client_assets": {"T6_STARTUP_CACHE_ROOT": {"path": "cache/startup"}}
    })
}

pub fn write_receipt(dir: &Path, receipt: &serde_json::Value) {
    fs::write(
        dir.join("prepared.json"),
        serde_json::to_vec_pretty(receipt).unwrap(),
    )
    .unwrap();
}

/// The fake verify's list: the good state of every product and install file now.
pub fn write_verify_list(dir: &Path, game: &Path, status: &str) {
    let mut lines = vec![format!("status\t{status}")];
    for (path, _) in products() {
        let bytes = fs::read(dir.join(path)).unwrap();
        lines.push(format!("p\t{path}\t{}\t{}", bytes.len(), fnv(&bytes)));
    }
    for (path, _) in GAME_FILES {
        let bytes = fs::read(game.join(path)).unwrap();
        lines.push(format!("i\t{path}\t{}\t{}", bytes.len(), fnv(&bytes)));
    }
    fs::write(dir.join("fixture-verify.tsv"), lines.join("\n")).unwrap();
}

/// A complete prepared folder at `dir`, as `t6-prepare prepare` leaves it.
pub fn write_prepared(dir: &Path, game: &Path) {
    fs::create_dir_all(dir.join("mp_raid")).unwrap();
    fs::create_dir_all(dir.join("cache/zone-install")).unwrap();
    fs::create_dir_all(dir.join("cache/startup")).unwrap();
    fs::write(dir.join("t6-prepared-root.json"), MARKER).unwrap();
    for (path, bytes) in products() {
        fs::write(dir.join(path), bytes).unwrap();
    }
    write_receipt(dir, &receipt());
    write_verify_list(dir, game, "complete");
    fs::write(
        dir.join("fixture-ready.json"),
        serde_json::to_vec(&ready_doc()).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("fixture-identity.json"),
        serde_json::to_vec(&identity_doc()).unwrap(),
    )
    .unwrap();
}

/// `t6-session/identity-v1`: the readiness baseline and world without an address.
pub fn identity_doc() -> serde_json::Value {
    let ready = ready_doc();
    serde_json::json!({
        "schema": "t6-session/identity-v1",
        "baseline": ready["baseline"],
        "world": ready["world"],
    })
}

/// True if `bytes` hold `code` in any form the session host scans for.
pub fn holds_code(bytes: &[u8], code: &str) -> bool {
    secret::code_forms(code).iter().any(|form| {
        bytes
            .windows(form.len())
            .any(|window| window == form.as_bytes())
    })
}

/// Every file below `dir` (relative paths), for code-absence checks.
pub fn all_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = vec![];
    let mut stack = vec![dir.to_owned()];
    while let Some(folder) = stack.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// A readiness document matching the fixture prepared folder.
pub fn ready_doc() -> serde_json::Value {
    let scene = util::sha256(b"fixture scene");
    serde_json::json!({
        "schema": "t6-session/ready-v1",
        "address": "127.0.0.1:47123",
        "baseline": {
            "secondary": "fiveseven_mp",
            "scene_sha256": scene,
            "world_sha256": util::sha256(b"fixture world"),
            "profile_sha256": util::sha256(&profile_bytes()),
            "tick_duration_us": 20000
        },
        "world": {
            "schema": "t6-session/world-v4",
            "scene_sha256": scene,
            "collision_scene_sha256": scene,
            "collision_source_sha256": util::sha256(b"t6-direct-raid-clipmap/v1"),
            "transform_sha256": util::sha256(TRANSFORM),
            "brush_contents_mask": 8454161,
            "include_unclassified_triangles": true,
            "world_kind": "owned_fastfile_clipmap",
            "glass_collision": {"schema": "fixture-glass"}
        }
    })
}

/// Test-owned data, game and source folders below TEMP; removed on drop.
pub struct Setup {
    pub root: PathBuf,
    pub data: PathBuf,
    pub game: PathBuf,
    pub package: Package,
}

impl Setup {
    pub fn new(prefix: &str) -> Self {
        let root = temp_root().join(format!("nosblox-{prefix}-{}", util::unique_id()));
        let data = root.join("data");
        let game = root.join("Black Ops II");
        fs::create_dir_all(game.join("zone/all")).unwrap();
        fs::create_dir_all(&data).unwrap();
        for (path, bytes) in GAME_FILES {
            fs::write(game.join(path), bytes).unwrap();
        }
        Self {
            root,
            data,
            game,
            package: package(),
        }
    }

    pub fn layout(&self) -> Layout {
        Layout::new(&self.data, "bo2rust").unwrap()
    }

    pub fn rev(&self) -> String {
        self.package.port.as_ref().unwrap().runtime.rev.clone()
    }

    pub fn runtime_dir(&self) -> PathBuf {
        self.layout().runtime_dir(&self.rev())
    }

    /// Writes the three outputs and runtime.json the way `prepare` does.
    pub fn build(&self) {
        let dir = self.runtime_dir();
        fs::create_dir_all(dir.join("release")).unwrap();
        let bytes = fixture_bytes();
        let mut outputs = vec![];
        for name in OUTPUTS {
            fs::write(dir.join(name), bytes).unwrap();
            executable(&dir.join(name));
            outputs.push(serde_json::json!({"path": name, "size": bytes.len(), "sha256": util::sha256(bytes)}));
        }
        let record = serde_json::json!({
            "schema": "nosblox-port-runtime/v1",
            "package": "bo2rust",
            "rev": self.rev(),
            "outputs": outputs,
        });
        fs::write(
            dir.join("runtime.json"),
            serde_json::to_vec_pretty(&record).unwrap(),
        )
        .unwrap();
    }

    pub fn approve(&self) {
        let port = self.package.port.as_ref().unwrap();
        let record = session::read_runtime(&self.layout(), port).unwrap();
        let store = TrustStore::new(&self.data).unwrap();
        for output in &record.outputs {
            store
                .approve(&session::output_artifact(port, output), true)
                .unwrap();
        }
    }

    /// The imported prepared folder, as a successful import leaves it.
    pub fn assets(&self) -> PathBuf {
        let dir = self.layout().assets_dir();
        write_prepared(&dir, &self.game);
        dir
    }

    /// A prepared folder to import, outside the data and game folders.
    pub fn source(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        write_prepared(&dir, &self.game);
        dir
    }

    pub fn behave(&self, behavior: &str) {
        fs::write(
            self.layout().assets_dir().join("fixture-behavior.txt"),
            behavior,
        )
        .unwrap();
    }

    pub fn set_ready(&self, bytes: &[u8]) {
        fs::write(self.layout().assets_dir().join("fixture-ready.json"), bytes).unwrap();
    }

    /// The joiner window's script (`print <bytes>`, `print-code`, `marker`,
    /// `marker-other`, `sleep <ms>`, `exit <code>`, `wait`), one step per line.
    pub fn join_script(&self, script: &[u8]) {
        fs::write(
            self.layout().assets_dir().join("fixture-join-script.txt"),
            script,
        )
        .unwrap();
    }

    /// Runtime built and approved, prepared folder imported, content present.
    pub fn ready_to_launch(prefix: &str) -> Self {
        let setup = Self::new(prefix);
        setup.build();
        setup.approve();
        setup.assets();
        setup
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        // A session that is still running is stopped before its folder is removed.
        let _ = session::stop(&self.package, &self.data);
        for _ in 0..50 {
            if fs::remove_dir_all(&self.root).is_ok() || !self.root.exists() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        eprintln!("leftover fixture folder: {}", self.root.display());
    }
}

pub fn wait_until(what: &str, timeout_ms: u64, mut done: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub fn session_files(plan_session_dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(plan_session_dir).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(suffix))
        {
            found.push(path);
        }
    }
    found
}
