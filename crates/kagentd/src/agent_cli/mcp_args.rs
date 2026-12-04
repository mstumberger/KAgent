//! The arguments of `kagent mcp` (mcp-client.md section 8.5). The shapes of `claude mcp add` work unchanged. By hand, no new dependency.

#[derive(Debug, PartialEq, Clone)]
pub enum Enable {
    All,
    ReadOnlyHinted,
    Named(Vec<String>),
}

#[derive(Debug, PartialEq, Clone, Default)]
pub struct AddSpec {
    pub name: String,
    /// `http` (also `sse`) or `stdio`.
    pub transport: String,
    /// The address, or the command.
    pub target: String,
    pub args: Vec<String>,
    /// `Name: value` as given.
    pub headers: Vec<(String, String)>,
    /// `Name=VAR`: the value is the variable's.
    pub headers_from_env: Vec<(String, String)>,
    /// `--header-stdin Name`: the value is read from stdin.
    pub header_stdin: Vec<String>,
    pub env: Vec<(String, String)>,
    pub local: bool,
    pub scope: Option<String>,
}

/// `kagent mcp login` (mcp-client.md section 9.11).
#[derive(Debug, PartialEq, Clone, Default)]
pub struct LoginSpec {
    pub name: String,
    /// The confirmation is answered yes without asking.
    pub yes: bool,
    /// The owner's "on my network" for the sign-in server's hosts.
    pub auth_local: bool,
    pub client_id: Option<String>,
    /// The variable that holds the client secret (never the secret on the command line).
    pub client_secret_env: Option<String>,
    pub no_browser: bool,
}

#[derive(Debug, PartialEq, Clone)]
pub enum McpCmd {
    Help,
    List,
    Get(String),
    Add(AddSpec),
    AddJson { name: String, json: String },
    Remove(String),
    Enable(String),
    Disable(String),
    Test(String),
    Tools { name: String, enable: Option<Enable>, disable: Vec<String> },
    Login(LoginSpec),
    Logout(String),
}

pub const USAGE: &str = "usage: kagent mcp <command>   (the owner's commands: they use the owner's token, never an agent's)
  list                                   the servers and their state
  get <name>                             one server, its header names (values are never shown), its tools
  add [--transport http|sse|stdio] <name> <url-or-command> [args...]
      [--header \"Name: value\"]... [--header-from-env \"Name=VAR\"]... [--header-stdin Name]
      [--env NAME=value]... [--local] [--scope user|project|local: ignored]
  add <name> -- <command> [args...]      a program on this machine
  add-json <name> '<json>'               {\"type\":\"http\",\"url\":..,\"headers\":{..}} or {\"command\":..,\"args\":[..],\"env\":{..}}
  remove <name> | enable <name> | disable <name> | test <name>
  tools <name> [--enable all|read-only-hinted|<tool>...] [--disable <tool>...]
  login <name> [--yes] [--auth-on-my-network] [--client-id ID] [--client-secret-from-env VAR] [--no-browser]
                                         sign in to a server at an address (OAuth): shows where it sends you, opens
                                         your browser and prints the address too; the tokens are never shown
  logout <name>                          sign out: the tokens are deleted
A token on the command line stays in your shell's history: use --header-from-env or --header-stdin.
exit codes: 0 done, 1 refused or failed (the sentence is on stderr), 2 usage";

const VALUE_OPTIONS: [&str; 10] = ["--scope", "-s", "--transport", "-t", "--header", "-H", "--header-from-env", "--header-stdin", "--env", "-e"];

fn pair(text: &str, sep: char, what: &str) -> Result<(String, String), String> {
    let (a, b) = text.split_once(sep).ok_or_else(|| format!("{what} is Name{sep}value, not \"{}\"", text.chars().take(20).collect::<String>()))?;
    if a.trim().is_empty() {
        return Err(format!("{what} has no name"));
    }
    Ok((a.trim().to_string(), if sep == ':' { b.trim().to_string() } else { b.to_string() }))
}

fn add(rest: &[String]) -> Result<AddSpec, String> {
    let mut spec = AddSpec::default();
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let a = rest[i].as_str();
        if a == "--" {
            positional.extend(rest[i + 1..].iter().cloned());
            if spec.transport.is_empty() {
                spec.transport = "stdio".into();
            }
            break;
        }
        if a == "--local" {
            spec.local = true;
        } else if VALUE_OPTIONS.contains(&a) {
            let value = rest.get(i + 1).ok_or_else(|| format!("{a} needs a value"))?.clone();
            i += 1;
            match a {
                "--scope" | "-s" => spec.scope = Some(value),
                "--transport" | "-t" => {
                    spec.transport = match value.as_str() {
                        "http" | "sse" | "streamable-http" => "http".into(),
                        "stdio" => "stdio".into(),
                        other => return Err(format!("--transport is http, sse or stdio, not \"{}\"", other.chars().take(20).collect::<String>())),
                    }
                }
                "--header" | "-H" => spec.headers.push(pair(&value, ':', "--header")?),
                "--header-from-env" => spec.headers_from_env.push(pair(&value, '=', "--header-from-env")?),
                "--header-stdin" => spec.header_stdin.push(value),
                _ => spec.env.push(pair(&value, '=', "--env")?),
            }
        } else if a.starts_with('-') && a.len() > 1 {
            return Err(format!("unknown option {a} (the arguments of a program go after --)"));
        } else {
            positional.push(a.to_string());
        }
        i += 1;
    }
    let mut it = positional.into_iter();
    spec.name = it.next().ok_or("add needs a name")?;
    spec.target = it.next().ok_or("add needs an address or a command")?;
    spec.args = it.collect();
    if spec.transport.is_empty() {
        spec.transport = if spec.target.starts_with("http://") || spec.target.starts_with("https://") { "http".into() } else { "stdio".into() };
    }
    if spec.transport == "http" && !spec.args.is_empty() {
        return Err(format!("unexpected argument '{}': an address takes no arguments", spec.args[0]));
    }
    if spec.transport == "stdio" && (!spec.headers.is_empty() || !spec.headers_from_env.is_empty() || !spec.header_stdin.is_empty() || spec.local) {
        return Err("headers and --local belong to a server at an address".into());
    }
    if spec.transport == "http" && !spec.env.is_empty() {
        return Err("--env belongs to a program on this machine".into());
    }
    Ok(spec)
}

fn login(rest: &[String]) -> Result<LoginSpec, String> {
    let mut spec = LoginSpec::default();
    let mut i = 0;
    while i < rest.len() {
        let a = rest[i].as_str();
        match a {
            "--yes" | "-y" => spec.yes = true,
            "--auth-on-my-network" => spec.auth_local = true,
            "--no-browser" => spec.no_browser = true,
            "--client-id" | "--client-secret-from-env" => {
                let v = rest.get(i + 1).filter(|v| !v.starts_with("--")).ok_or_else(|| format!("{a} needs a value"))?.clone();
                i += 1;
                if a == "--client-id" {
                    spec.client_id = Some(v);
                } else {
                    spec.client_secret_env = Some(v);
                }
            }
            "--client-secret" => return Err("a secret on the command line stays in your shell's history: use --client-secret-from-env VAR".into()),
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            name if spec.name.is_empty() => spec.name = name.to_string(),
            extra => return Err(format!("unexpected argument '{extra}'")),
        }
        i += 1;
    }
    if spec.name.is_empty() {
        return Err("login needs a server name".into());
    }
    if spec.client_secret_env.is_some() && spec.client_id.is_none() {
        return Err("--client-secret-from-env goes with --client-id".into());
    }
    Ok(spec)
}

/// The arguments after `mcp`.
pub fn parse(args: &[String]) -> Result<McpCmd, String> {
    let Some(first) = args.first() else { return Ok(McpCmd::Help) };
    let rest = &args[1..];
    let one = |what: &str| -> Result<String, String> {
        match rest {
            [name] => Ok(name.clone()),
            [] => Err(format!("{first} needs {what}")),
            [_, extra, ..] => Err(format!("unexpected argument '{extra}'")),
        }
    };
    Ok(match first.as_str() {
        "-h" | "--help" | "help" => McpCmd::Help,
        "list" if rest.is_empty() => McpCmd::List,
        "list" => return Err(format!("unexpected argument '{}'", rest[0])),
        "get" => McpCmd::Get(one("a server name")?),
        "remove" => McpCmd::Remove(one("a server name")?),
        "enable" => McpCmd::Enable(one("a server name")?),
        "disable" => McpCmd::Disable(one("a server name")?),
        "test" => McpCmd::Test(one("a server name")?),
        "login" => McpCmd::Login(login(rest)?),
        "logout" => McpCmd::Logout(one("a server name")?),
        "add" => McpCmd::Add(add(rest)?),
        "add-json" => match rest {
            [name, json] => McpCmd::AddJson { name: name.clone(), json: json.clone() },
            _ => return Err("add-json needs a name and a JSON entry".into()),
        },
        "tools" => {
            let name = rest.first().ok_or("tools needs a server name")?.clone();
            let (mut enable, mut disable): (Option<Enable>, Vec<String>) = (None, Vec::new());
            let mut i = 1;
            while i < rest.len() {
                let flag = rest[i].as_str();
                if flag != "--enable" && flag != "--disable" {
                    return Err(format!("unexpected argument '{flag}'"));
                }
                let mut values: Vec<String> = Vec::new();
                i += 1;
                while i < rest.len() && !rest[i].starts_with("--") {
                    values.push(rest[i].clone());
                    i += 1;
                }
                if values.is_empty() {
                    return Err(format!("{flag} needs all, read-only-hinted, or tool names"));
                }
                if flag == "--disable" {
                    disable.extend(values);
                } else {
                    enable = Some(match values.as_slice() {
                        [w] if w == "all" => Enable::All,
                        [w] if w == "read-only-hinted" || w == "read-only" => Enable::ReadOnlyHinted,
                        _ => Enable::Named(values),
                    });
                }
            }
            McpCmd::Tools { name, enable, disable }
        }
        other => return Err(format!("no command 'mcp {other}'")),
    })
}
