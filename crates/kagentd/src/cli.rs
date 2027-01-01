//! The subcommands of `kagentd` other than `serve`.

use crate::{import, mcp, net, paths};

/// Run subcommand `arg` (anything else prints the usage and exits).
pub fn run(arg: &str) {
    match arg {
        "audit" => {
            if std::env::args().nth(2).as_deref() == Some("verify") {
                let path = paths::Paths::resolve().data.join("audit.jsonl");
                match kagent_core::audit::verify(&path) {
                    Ok(n) => println!("OK: {n} records, chain intact ({})", path.display()),
                    Err((line, reason)) => {
                        println!("BROKEN at line {line}: {reason} ({})", path.display());
                        std::process::exit(1);
                    }
                }
            } else {
                usage();
            }
        }
        "backup" => std::process::exit(crate::backup::main(&std::env::args().skip(2).collect::<Vec<_>>())),
        "sudoers" => print_sudoers(),
        // `kagentd doctor --self`: what the running daemon costs, against the budgets (footprint.md).
        "doctor" if std::env::args().any(|a| a == "--self") => std::process::exit(crate::footprint_api::doctor_self()),
        "mikrotik-setup" => net::print_setup(&std::env::args().nth(2).unwrap_or_else(|| "<this-PC-IP>".into())),
        "router-unblock" => {
            // Undo path of blocks made before the network guard's registry (their journal records hold this command). It removes only
            // what the registry holds: the agent can run this command too, so it never removes an entry KAgent did not make
            // (network-guard.md section 5.3).
            let addr = std::env::args().nth(2).unwrap_or_default();
            let token = std::fs::read_to_string(paths::Paths::resolve().token()).unwrap_or_default();
            let out = kagent_core::footprint::std_command("curl")
                .args(["-fsS", "-X", "POST", "-H", &format!("Authorization: Bearer {}", token.trim()), "-H", "Content-Type: application/json", "-d", &serde_json::json!({"address": addr}).to_string(), "http://127.0.0.1:7878/api/net/unblock"])
                .status();
            std::process::exit(if out.is_ok_and(|s| s.success()) { 0 } else { 1 });
        }
        "mcp" => {
            // stdout is the protocol channel: logs must not go there.
            let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
            if let Err(e) = rt.block_on(mcp::serve_stdio()) {
                eprintln!("kagentd mcp: {e:#}");
                std::process::exit(1);
            }
        }
        // `kagent import --from claude|zcode ...` (import.md section 5).
        "import" => import::cli::run(&std::env::args().skip(2).collect::<Vec<_>>()),
        _ => usage(),
    }
}

/// Owner action (never executed by KAgent): install the root helper + sudoers rule.
fn print_sudoers() {
    let user = std::env::var("USER").unwrap_or_else(|_| "<your-user>".into());
    let repo = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_else(|_| ".".into());
    if let Some(line) = kagent_core::tools::privop::setup_oneliner() {
        println!("# KAgent root helper setup: paste this ONE line into a terminal (asks for your password once):");
        println!("{line}");
        println!();
        println!("# Or step by step from the source tree:");
    } else {
        println!("# KAgent root helper setup. Review, then run these yourself (KAgent never runs sudo).");
    }
    println!("# must print nothing: the agent can write this folder, so build the helper only from committed code you have read");
    println!("git -C {repo} status --porcelain crates/kagent-priv Cargo.lock");
    println!("# the commit the helper is built from: read its changes to crates/kagent-priv first");
    println!("git -C {repo} log -1 --format=%H -- crates/kagent-priv");
    println!("cd {repo}");
    println!("cargo build --release -p kagent-priv");
    println!("sudo install -o root -g root -m 0755 target/release/kagent-priv {}", kagent_core::tools::privop::DEFAULT_HELPER);
    println!("echo '{user} ALL=(root) NOPASSWD: {}' | sudo tee /etc/sudoers.d/kagent", kagent_core::tools::privop::DEFAULT_HELPER);
    println!("sudo chmod 0440 /etc/sudoers.d/kagent && sudo visudo -c");
    println!();
    println!("# After an update of KAgent that adds helper operations (system update and upgrade, the root shell's");
    println!("# switch): build and install the helper again with the two lines above; the sudoers line stays as it is.");
    println!();
    println!("# Optional: the root shell (the shell tool's sudo option). Once on, ANY command you confirm runs as root;");
    println!("# each one still asks, every time. On:");
    println!("# sudo mkdir -p /etc/kagent && sudo touch /etc/kagent/allow-root-shell");
    println!("# Off: sudo rm -f /etc/kagent/allow-root-shell");
    println!("# Remove everything: sudo rm /etc/sudoers.d/kagent {}", kagent_core::tools::privop::DEFAULT_HELPER);
}

pub fn usage() {
    eprintln!("usage: kagentd [serve | audit verify | backup | sudoers | mcp | import | replay <recording.json> | doctor --self]");
    std::process::exit(2);
}
