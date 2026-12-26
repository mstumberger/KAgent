//! The only values that vary in a `gh` call of the readiness guard (pr-readiness.md section 5.1): a repository and a pull request
//! number, each made only through its check. A stored one is checked again when it is read (serde goes through the same check), so a
//! hand-edited file cannot carry free text into an argument.

use serde::{Deserialize, Serialize};

/// `owner/name` of a repository on github.com. Stricter than GitHub may need: widen in review, never loosen to free text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Repo {
    owner: String,
    name: String,
}

fn owner_ok(s: &str) -> bool {
    let mut c = s.chars();
    (1..=39).contains(&s.len()) && c.next().is_some_and(|f| f.is_ascii_alphanumeric()) && c.all(|x| x.is_ascii_alphanumeric() || x == '-')
}

fn name_ok(s: &str) -> bool {
    (1..=100).contains(&s.len())
        && !s.starts_with('-')
        && !s.starts_with('.')
        && s.chars().all(|x| x.is_ascii_alphanumeric() || matches!(x, '.' | '_' | '-'))
}

impl Repo {
    fn new(owner: &str, name: &str) -> Result<Repo, String> {
        if !owner_ok(owner) {
            return Err("the repository's owner is not a plain GitHub name".into());
        }
        if !name_ok(name) {
            return Err("the repository's name is not a plain GitHub name".into());
        }
        Ok(Repo { owner: owner.to_string(), name: name.to_string() })
    }

    /// `owner/name`, exactly two parts.
    pub fn parse(text: &str) -> Result<Repo, String> {
        match text.split('/').collect::<Vec<_>>().as_slice() {
            [o, n] => Repo::new(o, n),
            _ => Err("a repository is owner/name".into()),
        }
    }

    /// The path of a checked push URL (`/owner/name.git`): one leading `/` and one trailing `.git` off, then exactly two parts.
    pub fn from_push_path(path: &str) -> Result<Repo, String> {
        let p = path.strip_prefix('/').unwrap_or(path);
        let p = p.strip_suffix(".git").unwrap_or(p);
        Repo::parse(p)
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn shown(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    /// `github.com/owner/name`: the `[HOST/]OWNER/REPO` form of `-R`, so `gh` never picks the host from its own config.
    pub fn qualified(&self) -> String {
        format!("{}/{}", super::gh::HOST, self.shown())
    }
}

impl TryFrom<String> for Repo {
    type Error = String;
    fn try_from(s: String) -> Result<Repo, String> {
        Repo::parse(&s)
    }
}

impl From<Repo> for String {
    fn from(r: Repo) -> String {
        r.shown()
    }
}

/// A pull request number, 1 to 999999999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct PrNumber(u32);

pub const MAX_PR_NUMBER: u64 = 999_999_999;

impl PrNumber {
    pub fn new(n: u64) -> Result<PrNumber, String> {
        if (1..=MAX_PR_NUMBER).contains(&n) {
            Ok(PrNumber(n as u32))
        } else {
            Err(format!("a pull request number is between 1 and {MAX_PR_NUMBER}"))
        }
    }

    /// Digits only, no leading zero, at most nine (`^[1-9][0-9]{0,8}$`).
    pub fn parse(text: &str) -> Result<PrNumber, String> {
        let digits = !text.is_empty() && text.len() <= 9 && text.bytes().all(|b| b.is_ascii_digit()) && !text.starts_with('0');
        if !digits {
            return Err("a pull request number is digits only".into());
        }
        PrNumber::new(text.parse::<u64>().map_err(|_| "a pull request number is digits only".to_string())?)
    }

    pub fn get(self) -> u32 {
        self.0
    }
}

impl std::fmt::Display for PrNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl TryFrom<u64> for PrNumber {
    type Error = String;
    fn try_from(n: u64) -> Result<PrNumber, String> {
        PrNumber::new(n)
    }
}

impl From<PrNumber> for u64 {
    fn from(n: PrNumber) -> u64 {
        n.0 as u64
    }
}
