//! How the contexts of a kubeconfig sign in (kubernetes.md section 4; security work), read from kubectl's own JSON view of the file. Only names
//! and two yes-or-no facts are kept: the types below have no place for a credential, and no error quotes what was read.

use serde::de::IgnoredAny;
use serde::Deserialize;

use crate::net::guard::clean;

#[derive(Deserialize)]
struct View {
    contexts: Option<Vec<Context>>,
    users: Option<Vec<User>>,
}

#[derive(Deserialize)]
struct Context {
    name: String,
    context: Option<ContextBody>,
}

#[derive(Deserialize)]
struct ContextBody {
    user: Option<String>,
}

#[derive(Deserialize)]
struct User {
    name: String,
    user: Option<UserBody>,
}

/// `IgnoredAny` reads a value and keeps nothing of it: only that it is there.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct UserBody {
    exec: Option<IgnoredAny>,
    auth_provider: Option<IgnoredAny>,
}

/// How a context signs in. A later part adds helpers from a fixed root-owned list here, and nowhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// With what the file itself holds (a certificate, a token): kubectl starts no other program.
    InFile,
    /// Through a program (aws, gcloud, az, kubelogin, any `exec` or `auth-provider`).
    Helper,
}

pub const NEEDS_CLOUD: &str = "needs cloud sign-in, not supported yet";

/// The contexts of one kubeconfig: each name, and how it signs in (`None`: its user is not in the file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contexts(Vec<(String, Option<SignIn>)>);

impl Contexts {
    /// From the output of `config view --output=json`.
    pub fn parse(json: &str) -> Result<Self, String> {
        // The parser's own message can quote the text: it is dropped.
        let view: View = serde_json::from_str(json).map_err(|_| "kubectl's view of the kubeconfig could not be read".to_string())?;
        let users = view.users.unwrap_or_default();
        let how = |name: &str| {
            let mut same = users.iter().filter(|u| u.name == name).peekable();
            same.peek()?;
            let helper = same.any(|u| u.user.as_ref().is_some_and(|b| b.exec.is_some() || b.auth_provider.is_some()));
            Some(if helper { SignIn::Helper } else { SignIn::InFile })
        };
        Ok(Self(view.contexts.unwrap_or_default().into_iter().map(|c| (c.name, c.context.and_then(|b| b.user).and_then(|u| how(&u)))).collect()))
    }

    /// How `context` signs in, or why it cannot be used.
    pub fn sign_in(&self, context: &str) -> Result<SignIn, String> {
        let mut same = self.0.iter().filter(|(n, _)| n == context).peekable();
        if same.peek().is_none() {
            let names: Vec<String> = self.0.iter().take(20).map(|(n, _)| clean::line(n, 100)).collect();
            return Err(format!("the kubeconfig has no context '{}'. It has: {}", clean::line(context, 100), if names.is_empty() { "none".into() } else { names.join(", ") }));
        }
        let all: Vec<Option<SignIn>> = same.map(|(_, s)| *s).collect();
        if all.contains(&Some(SignIn::Helper)) {
            Ok(SignIn::Helper)
        } else if all.contains(&None) {
            Err(format!("the context '{}' names a user the kubeconfig does not have", clean::line(context, 100)))
        } else {
            Ok(SignIn::InFile)
        }
    }
}
