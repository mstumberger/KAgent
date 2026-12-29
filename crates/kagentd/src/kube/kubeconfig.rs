//! How the contexts of a kubeconfig sign in (kubernetes.md section 4; security work), read from kubectl's own JSON view of the file. Only names
//! and one word per context are kept: the types below have no place for a credential, and no error quotes what was read.

use std::path::Path;

use serde::de::IgnoredAny;
use serde::Deserialize;

use crate::net::guard::clean;

#[derive(Deserialize)]
struct View {
    contexts: Option<Vec<Context>>,
    users: Option<Vec<User>>,
    clusters: Option<Vec<Cluster>>,
}

#[derive(Deserialize)]
struct Context {
    name: String,
    context: Option<ContextBody>,
}

#[derive(Deserialize)]
struct ContextBody {
    user: Option<String>,
    cluster: Option<String>,
}

#[derive(Deserialize)]
struct User {
    name: String,
    user: Option<UserBody>,
}

/// `IgnoredAny` reads a value and keeps nothing of it: only that it is there. The paths are looked at and dropped.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct UserBody {
    exec: Option<IgnoredAny>,
    auth_provider: Option<IgnoredAny>,
    #[serde(rename = "tokenFile")]
    token_file: Option<IgnoredAny>,
    client_certificate: Option<String>,
    client_key: Option<String>,
}

#[derive(Deserialize)]
struct Cluster {
    name: String,
    cluster: Option<ClusterBody>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct ClusterBody {
    certificate_authority: Option<String>,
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

/// What the file says about one context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Signs(SignIn),
    /// `tokenFile`: kubectl would send what stands in another file to the server the kubeconfig names.
    TokenFile,
    /// A certificate or a key by a path from the kubeconfig's own folder: KAgent works on a copy elsewhere.
    Relative,
    /// Its user is not in the file.
    NoUser,
}

/// The contexts of one kubeconfig: each name, and how it signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contexts(Vec<(String, How)>);

impl Contexts {
    /// From the output of `config view --output=json` on the copy in `folder`. A path in that folder was a relative one: whether kubectl
    /// writes it out in full there is not known.
    pub fn parse(json: &str, folder: &Path) -> Result<Self, String> {
        // The parser's own message can quote the text: it is dropped.
        let view: View = serde_json::from_str(json).map_err(|_| "kubectl's view of the kubeconfig could not be read".to_string())?;
        let (users, clusters) = (view.users.unwrap_or_default(), view.clusters.unwrap_or_default());
        let relative = |p: &Option<String>| p.as_deref().filter(|p| !p.is_empty()).is_some_and(|p| !p.starts_with('/') || Path::new(p).starts_with(folder));
        let how = |c: Option<ContextBody>| {
            let (user, cluster) = c.map(|c| (c.user, c.cluster)).unwrap_or_default();
            // Two entries of one name: the worst counts.
            let same: Vec<&User> = users.iter().filter(|u| Some(&u.name) == user.as_ref()).collect();
            let any = |f: &dyn Fn(&UserBody) -> bool| same.iter().any(|u| u.user.as_ref().is_some_and(f));
            if same.is_empty() {
                How::NoUser
            } else if any(&|b| b.exec.is_some() || b.auth_provider.is_some()) {
                How::Signs(SignIn::Helper)
            } else if any(&|b| b.token_file.is_some()) {
                How::TokenFile
            } else if any(&|b| relative(&b.client_certificate) || relative(&b.client_key)) || clusters.iter().any(|c| Some(&c.name) == cluster.as_ref() && c.cluster.as_ref().is_some_and(|b| relative(&b.certificate_authority))) {
                How::Relative
            } else {
                How::Signs(SignIn::InFile)
            }
        };
        Ok(Self(view.contexts.unwrap_or_default().into_iter().map(|c| (c.name, how(c.context))).collect()))
    }

    /// How `context` signs in, or why it cannot be used.
    pub fn sign_in(&self, context: &str) -> Result<SignIn, String> {
        let shown = clean::line(context, 100);
        let same: Vec<How> = self.0.iter().filter(|(n, _)| n == context).map(|(_, h)| *h).collect();
        let Some(first) = same.first() else {
            let names: Vec<String> = self.0.iter().take(20).map(|(n, _)| clean::line(n, 100)).collect();
            return Err(format!("the kubeconfig has no context '{shown}'. It has: {}", if names.is_empty() { "none".into() } else { names.join(", ") }));
        };
        // Two contexts of one name: the first that is refused counts.
        match same.iter().find(|h| **h != How::Signs(SignIn::InFile)).unwrap_or(first) {
            How::Signs(s) => Ok(*s),
            How::TokenFile => Err(format!("the user of the context '{shown}' has a tokenFile: kubectl would send what stands in that file to the server the kubeconfig names. Put the token itself in the kubeconfig")),
            How::Relative => Err(format!("the context '{shown}' names a certificate or a key by a relative path: write it as an absolute path, or put its data in the kubeconfig")),
            How::NoUser => Err(format!("the context '{shown}' names a user the kubeconfig does not have")),
        }
    }
}
