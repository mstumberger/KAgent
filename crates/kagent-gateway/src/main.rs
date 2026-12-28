//! `kagent-gateway run`: check, then serve. Every refusal is one line on standard error and the exit status of remote.md section 4.4.

use std::process::ExitCode;
use std::sync::Arc;

use kagent_core::remote::{Around, Refusal};
use kagent_gateway::{apk, daemon, door, serve, start};

const HELP: &str = "kagent-gateway run        start with the settings of KAgent (Settings -> Remote access)
kagent-gateway --version
kagent-gateway --help

It takes no setting, address or key as an argument.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["run"] => {
            let refusal = run();
            eprintln!("kagent-gateway: {refusal}");
            ExitCode::from(refusal.status())
        }
        ["--version"] => {
            println!("{}", kagent_gateway::version_line());
            ExitCode::SUCCESS
        }
        ["--help"] => {
            println!("{HELP}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{HELP}");
            ExitCode::from(2)
        }
    }
}

/// Runs until something ends it; what ended it.
fn run() -> Refusal {
    // A fixed level: no variable of the environment makes a library say more than this.
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_ansi(false).with_target(false).with_max_level(tracing::Level::INFO).init();
    let around = Around::of_this_process();
    let place = start::Place { config: kagent_core::agent::hooks::protect::dirs().0, around, uid: start::effective_uid() };
    let ready = match start::prepare(&place, chrono::Utc::now()) {
        Ok(r) => r,
        Err(refusal) => return refusal,
    };
    let door = match door::Paired::new(&ready.authority.cert) {
        Ok(door) => Arc::new(door),
        Err(refusal) => return refusal,
    };
    // The release this program runs from; a build folder is none.
    let release = std::env::current_exe().ok().and_then(|exe| kagent_core::release::installed_release(&exe));
    let offer = apk::Offer::look(release.map(|r| r.join("apk")).as_deref(), kagent_gateway::built_from(), place.uid);
    let gateway = serve::Gateway {
        ready,
        daemon_port: around.daemon_port,
        control: Arc::new(daemon::Daemon { port: around.daemon_port }),
        door,
        timing: serve::Timing::default(),
        counts: Arc::default(),
        offer,
    };
    match tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build() {
        Ok(rt) => rt.block_on(gateway.run()),
        Err(e) => Refusal::CannotListen(gateway.ready.listen.address, gateway.ready.listen.port, e.kind().to_string()),
    }
}
