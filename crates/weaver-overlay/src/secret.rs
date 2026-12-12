//! Values the user types that the model must never see (passwords, tokens).
//!
//! A [`Secret`] lives in memory only and is overwritten with zeros when
//! dropped; its `Debug` prints `••••`. The model gets an opaque handle
//! (`{{secret:1}}`) and the executor puts the value in at run time: in a
//! command through an environment variable (never argv), for `sudo` on
//! stdin, and the command's output has it masked before the model reads it.
//! The [`Vault`] is cleared when the task ends.

use std::fmt;

/// What stands in for a secret anywhere a person or the model could read it.
pub const MASK: &str = "••••";

/// Room reserved up front so typing never reallocates (a reallocation would
/// leave an unzeroed copy behind in freed memory).
const CAPACITY: usize = 256;

/// A value held only in memory and zeroed on drop.
pub struct Secret(Vec<u8>);

impl Secret {
    pub fn new() -> Secret {
        Secret(Vec::with_capacity(CAPACITY))
    }

    /// For tests and the vault's own copies.
    pub fn of(s: &str) -> Secret {
        let mut out = Secret(Vec::with_capacity(CAPACITY.max(s.len())));
        out.0.extend_from_slice(s.as_bytes());
        out
    }

    /// Typed text; refused once the reserved room is full.
    pub fn push(&mut self, s: &str) -> bool {
        if self.0.len() + s.len() > self.0.capacity() {
            return false;
        }
        self.0.extend_from_slice(s.as_bytes());
        true
    }

    /// Backspace: the last character.
    pub fn pop(&mut self) {
        let Some(last) = self.expose().chars().next_back() else { return };
        let keep = self.0.len() - last.len_utf8();
        self.0[keep..].fill(0);
        self.0.truncate(keep);
    }

    pub fn clear(&mut self) {
        self.0.fill(0);
        self.0.clear();
    }

    /// How many characters were typed, for the masked field.
    pub fn len(&self) -> usize {
        self.expose().chars().count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The value itself. Only the executor calls this, right before use.
    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.0).expect("built from &str only")
    }
}

impl Default for Secret {
    fn default() -> Secret {
        Secret::new()
    }
}

impl Clone for Secret {
    fn clone(&self) -> Secret {
        Secret::of(self.expose())
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Secret) -> bool {
        self.0 == other.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(MASK)
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // The whole buffer, not just `len`: popped bytes were zeroed already.
        self.0.fill(0);
        // Keep the compiler from treating the writes as dead.
        std::hint::black_box(&self.0);
    }
}

/// The handle the model sees for secret number `n`.
pub fn handle(n: u32) -> String {
    format!("{{{{secret:{n}}}}}")
}

/// The secrets of the running task, by handle number.
#[derive(Clone, Default)]
pub struct Vault(Vec<(u32, Secret)>);

impl fmt::Debug for Vault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Vault({} secrets)", self.0.len())
    }
}

/// A command ready to run: the shell text, its environment and its stdin.
#[derive(Debug)]
pub struct Prepared {
    /// What `sh -c` gets: handles replaced by `"$WEAVER_SECRET_n"`.
    pub script: String,
    /// `WEAVER_SECRET_n` → value, set on the child only.
    pub env: Vec<(String, Secret)>,
    /// Fed to the command's stdin (the sudo password, with a newline).
    pub stdin: Option<Secret>,
}

impl Vault {
    pub fn keep(&mut self, n: u32, secret: Secret) {
        self.0.retain(|(k, _)| *k != n);
        self.0.push((n, secret));
    }

    /// The task ended: every secret is dropped (and zeroed).
    pub fn forget(&mut self) {
        self.0.clear();
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn get(&self, n: u32) -> Option<&Secret> {
        self.0.iter().find(|(k, _)| *k == n).map(|(_, s)| s)
    }

    /// `text` with every handle replaced by its value (pasting and file
    /// writes, which never reach argv). Unknown handles are an error.
    pub fn substitute(&self, text: &str) -> Result<Secret, String> {
        let mut out = Secret(Vec::with_capacity(text.len() + CAPACITY));
        let mut rest = text;
        for (before, n, after) in Handles(text) {
            out.0.extend_from_slice(before.as_bytes());
            let s = self.get(n).ok_or_else(|| unknown(n))?;
            out.0.extend_from_slice(s.expose().as_bytes());
            rest = after;
        }
        out.0.extend_from_slice(rest.as_bytes());
        Ok(out)
    }

    /// A shell command: handles become environment variables, and a
    /// `sudo` command with a `password` handle reads it on stdin.
    pub fn prepare(&self, cmd: &str, password: Option<&str>) -> Result<Prepared, String> {
        let mut script = String::new();
        let mut env: Vec<(String, Secret)> = Vec::new();
        let mut rest = cmd;
        for (before, n, after) in Handles(cmd) {
            let s = self.get(n).ok_or_else(|| unknown(n))?;
            let var = format!("WEAVER_SECRET_{n}");
            script.push_str(before);
            script.push_str(&format!("\"${var}\""));
            if !env.iter().any(|(v, _)| *v == var) {
                env.push((var, s.clone()));
            }
            rest = after;
        }
        script.push_str(rest);
        let stdin = match password {
            None => None,
            Some(p) => {
                let n = only_handle(p)?;
                let s = self.get(n).ok_or_else(|| unknown(n))?;
                let Some(args) = sudo_args(&script) else {
                    return Err("run_command: `password` is only for commands that start with sudo".into());
                };
                script = format!("sudo -S -p '' {args}");
                let mut line = s.clone();
                line.push("\n");
                Some(line)
            }
        };
        Ok(Prepared { script, env, stdin })
    }

    /// Command output for the model: every secret value masked.
    pub fn redact(&self, text: &str) -> String {
        self.0.iter().filter(|(_, s)| !s.is_empty()).fold(text.to_owned(), |t, (_, s)| t.replace(s.expose(), MASK))
    }
}

/// What follows `sudo ` when `cmd` starts with it.
pub fn sudo_args(cmd: &str) -> Option<&str> {
    let t = cmd.trim_start();
    t.strip_prefix("sudo").filter(|r| r.starts_with(char::is_whitespace)).map(str::trim_start)
}

/// `text` with handles shown as `••••` (permission cards).
pub fn masked(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    for (before, _, after) in Handles(text) {
        out.push_str(before);
        out.push_str(MASK);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Whether `text` names any secret handle.
pub fn mentions(text: &str) -> bool {
    Handles(text).next().is_some()
}

fn unknown(n: u32) -> String {
    format!("{} is not a value the user gave in this task", handle(n))
}

fn only_handle(p: &str) -> Result<u32, String> {
    match Handles(p.trim()).next() {
        Some(("", n, "")) => Ok(n),
        _ => Err(format!("run_command: `password` must be a handle like {}", handle(1))),
    }
}

/// Iterates `(text before, n, text after)` for each `{{secret:n}}`.
struct Handles<'a>(&'a str);

impl<'a> Iterator for Handles<'a> {
    type Item = (&'a str, u32, &'a str);
    fn next(&mut self) -> Option<Self::Item> {
        let mut from = 0;
        loop {
            let start = from + self.0[from..].find("{{secret:")?;
            let body = &self.0[start + 9..];
            let end = body.find("}}")?;
            match body[..end].parse::<u32>() {
                Ok(n) => {
                    let before = &self.0[..start];
                    let after = &body[end + 2..];
                    self.0 = after;
                    return Some((before, n, after));
                }
                Err(_) => from = start + 9,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> Vault {
        let mut v = Vault::default();
        v.keep(1, Secret::of("hunter2"));
        v.keep(2, Secret::of("tok-XYZ"));
        v
    }

    #[test]
    fn handles_are_substituted_at_run_time() {
        let v = vault();
        assert_eq!(v.substitute("pw={{secret:1}} t={{secret:2}}.").unwrap().expose(), "pw=hunter2 t=tok-XYZ.");
        assert_eq!(v.substitute("no handles {{secret:x}}").unwrap().expose(), "no handles {{secret:x}}");
        assert!(v.substitute("{{secret:9}}").unwrap_err().contains("{{secret:9}}"));
        let p = v.prepare("curl -H 'Auth: {{secret:2}}' x | grep {{secret:2}}", None).unwrap();
        assert_eq!(p.script, "curl -H 'Auth: \"$WEAVER_SECRET_2\"' x | grep \"$WEAVER_SECRET_2\"");
        assert_eq!(p.env.len(), 1);
        assert_eq!((p.env[0].0.as_str(), p.env[0].1.expose()), ("WEAVER_SECRET_2", "tok-XYZ"));
        assert!(!p.script.contains("tok-XYZ"));
    }

    #[test]
    fn sudo_gets_the_password_on_stdin() {
        let v = vault();
        let p = v.prepare("  sudo apt update", Some("{{secret:1}}")).unwrap();
        assert_eq!(p.script, "sudo -S -p '' apt update");
        assert_eq!(p.stdin.as_ref().map(Secret::expose), Some("hunter2\n"));
        assert!(v.prepare("ls", Some("{{secret:1}}")).unwrap_err().contains("only for commands that start with sudo"));
        assert!(v.prepare("sudo ls", Some("hunter2")).unwrap_err().contains("handle"));
        assert!(v.prepare("sudoku", Some("{{secret:1}}")).is_err());
    }

    #[test]
    fn secrets_never_print_and_are_masked() {
        let v = vault();
        assert_eq!(format!("{:?}", Secret::of("hunter2")), MASK);
        assert!(!format!("{v:?} {:?}", v.prepare("x {{secret:1}}", None).unwrap()).contains("hunter2"));
        assert_eq!(v.redact("you typed hunter2!"), "you typed ••••!");
        assert_eq!(masked("echo {{secret:1}} > f"), "echo •••• > f");
        assert!(mentions("a {{secret:3}}") && !mentions("a {{secret}}"));
    }

    #[test]
    fn typing_edits_and_forgetting() {
        let mut s = Secret::new();
        assert!(s.push("pä") && s.push("ss"));
        s.pop();
        assert_eq!((s.expose(), s.len()), ("päs", 3));
        s.pop();
        s.pop();
        assert_eq!(s.expose(), "p");
        let mut v = vault();
        v.forget();
        assert!(v.is_empty() && v.substitute("{{secret:1}}").is_err());
    }
}
