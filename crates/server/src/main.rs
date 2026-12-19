//! Hippocompass local server and pairing CLI.
//!
//! - `hippocompass-server` — run the local app server + web UI
//! - `hippocompass-server pair [--remote]` — print a one-time connect link for
//!   the web UI (optionally through OpenTunnel for phone testing)

use std::time::Duration;

use hippocompass_server::shell::{db, opencode, opencode_app, preview::PreviewCache, repo};
use hippocompass_server::{AppState, auth, router};
use hippocompass_services::DEFAULT_SERVER_ADDR;
use serde::Deserialize;
use tokio::net::TcpListener;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("serve") => serve().await,
        Some("pair") => pair(&args[1..]).await,
        Some("-h") | Some("--help") | Some("help") => {
            print_help();
            Ok(())
        }
        Some(other) => {
            eprintln!("unknown command `{other}`\n");
            print_help();
            std::process::exit(2);
        }
    }
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let addr =
        std::env::var("HIPPOCOMPASS_ADDR").unwrap_or_else(|_| DEFAULT_SERVER_ADDR.to_owned());
    let data_dir = auth::data_dir();
    opencode_app::sync_app_config(&data_dir)?;
    let media_dir = data_dir.join("media");
    std::fs::create_dir_all(&media_dir)?;
    let password = auth::resolve_password(&data_dir)?;

    let db_path = data_dir.join("hippocompass.db");
    let conn = db::open(&db_path)?;
    let seeded = repo::seed_demo_if_empty(&conn)?;
    if seeded > 0 {
        eprintln!("Seeded demo graph with {seeded} thoughts");
    }
    let mut state = AppState::new(conn, password);
    state.preview = PreviewCache::with_disk_dir(data_dir.join("cache/previews"));
    tokio::spawn(opencode::run_event_bridge(state.clone()));
    let app = router(state);

    let listener = TcpListener::bind(&addr).await?;
    eprintln!(
        "Hippocompass server listening on http://{addr} (data: {})",
        data_dir.display()
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

#[derive(Deserialize)]
struct PairResponse {
    code: String,
    expires_in: u64,
}

async fn pair(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let mut remote = false;
    for arg in args {
        match arg.as_str() {
            "--remote" => remote = true,
            "-h" | "--help" => {
                print_pair_help();
                return Ok(());
            }
            other => {
                eprintln!("unknown flag `{other}`\n");
                print_pair_help();
                std::process::exit(2);
            }
        }
    }

    let data_dir = auth::data_dir();
    let password = auth::resolve_password(&data_dir)?;
    let base = server_url();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let response = client
        .post(format!("{}/api/pair", base.trim_end_matches('/')))
        .basic_auth(auth::USERNAME, Some(&password))
        .send()
        .await
        .map_err(|error| {
            format!(
                "could not reach the local Hippocompass server at {base}: {error}\nStart it first with `hippocompass-server`."
            )
        })?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(format!("pair request failed ({status}): {body}").into());
    }
    let pairing: PairResponse = response.json().await?;

    let local_link = format!(
        "{}/auth/connect/{}",
        base.trim_end_matches('/'),
        pairing.code
    );
    let mut links = vec![local_link];
    if remote {
        let port = server_port()?;
        let tunnel_url = ensure_tunnel_route(port)?;
        links.insert(
            0,
            format!(
                "{}/auth/connect/{}",
                tunnel_url.trim_end_matches('/'),
                pairing.code
            ),
        );
    }

    println!();
    println!(
        "  Open a link to connect. Links work once and expire in {} minutes.",
        pairing.expires_in / 60
    );
    println!();
    for link in &links {
        println!("  {link}");
    }
    println!();
    Ok(())
}

fn server_url() -> String {
    std::env::var("HIPPOCOMPASS_SERVER_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:4280".to_owned())
}

fn server_port() -> Result<u16, Box<dyn std::error::Error>> {
    if let Ok(addr) = std::env::var("HIPPOCOMPASS_ADDR")
        && let Some((_, port)) = addr.rsplit_once(':')
        && let Ok(port) = port.parse::<u16>()
    {
        return Ok(port);
    }
    let url = server_url();
    let rest = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
    let authority = rest.split('/').next().unwrap_or(rest);
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if let Some((_, port)) = host_port.rsplit_once(':')
        && let Ok(port) = port.parse::<u16>()
    {
        return Ok(port);
    }
    Ok(if url.starts_with("https://") { 443 } else { 80 })
}

/// Create/reuse an OpenTunnel route to the local server port and return its URL.
fn ensure_tunnel_route(port: u16) -> Result<String, Box<dyn std::error::Error>> {
    let target = format!("127.0.0.1:{port}");
    let output = std::process::Command::new("opentunnel")
        .args(["route", "add", &target])
        .output()
        .map_err(|error| {
            format!(
                "could not run `opentunnel` ({error}). Install OpenTunnel CLI first: https://opentunnel.xyz"
            )
        })?;
    if !output.status.success() {
        return Err(format!(
            "`opentunnel route add {target}` failed: {}{}",
            String::from_utf8_lossy(&output.stdout).trim(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some(url) = find_https_url(&stdout) {
        return Ok(url);
    }

    // Adding an existing route may not reprint its URL; look it up instead.
    let list = std::process::Command::new("opentunnel")
        .args(["route", "list"])
        .output()?;
    let listing = String::from_utf8_lossy(&list.stdout);
    for line in listing.lines() {
        if (line.contains(&target) || line.contains(&format!(":{port}")))
            && let Some(url) = find_https_url(line)
        {
            return Ok(url);
        }
    }
    Err(format!(
        "OpenTunnel added the route for {target}, but no https URL was found in its output:\n{stdout}"
    )
    .into())
}

fn find_https_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| word.starts_with("https://"))
        .map(|word| word.trim_end_matches([',', '.']).to_owned())
}

fn print_help() {
    println!(
        "Hippocompass local server\n\n\
         Usage:\n  \
           hippocompass-server [serve]        Run the local server + web UI\n  \
           hippocompass-server pair [--remote] Print one-time connect link(s)\n\n\
         Environment:\n  \
           HIPPOCOMPASS_ADDR         bind address (default {DEFAULT_SERVER_ADDR})\n  \
           HIPPOCOMPASS_DATA_DIR     data directory (default ~/.local/share/hippocompass)\n  \
           HIPPOCOMPASS_PASSWORD     override the stored password\n  \
           HIPPOCOMPASS_SERVER_URL   server URL used by `pair` (default http://127.0.0.1:4280)"
    );
}

fn print_pair_help() {
    println!(
        "Print one-time links to connect a browser or app\n\n\
         Usage: hippocompass-server pair [--remote]\n\n\
         Flags:\n  \
           --remote   Route through OpenTunnel so the link works from other devices (e.g. your phone)\n  \
           -h, --help Show this help\n\n\
         Links work once and expire in 5 minutes. The pairing code is minted by the\n\
         running local server, so start `hippocompass-server` first."
    );
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
