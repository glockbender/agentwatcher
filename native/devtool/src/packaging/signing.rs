//! The certificate the app is signed with. macOS keeps the permissions it gave the app for the
//! certificate, so every release carries the same one (ADR-0078). It is pinned by its hash:
//! another certificate of the same name would lose the permissions without a word.
use super::*;
use std::env::var;
use std::io::Write;

/// The SHA-1 of the certificate, in the form `codesign` takes and prints it.
const PINNED: &str = "native/devtool/src/packaging/release-certificate.sha1";
const NAME: &str = "Agent Watch Release";
const BUNDLE: &str = "com.glockbender.agentwatch";
/// The certificate with its key as a PKCS #12 file in Base64, and the password of that file.
const SECRETS: [&str; 2] = ["RELEASE_CERTIFICATE", "RELEASE_CERTIFICATE_PASSWORD"];

/// What `codesign` signs with: a certificate in the person's keychain or in one of ours, or `-`.
#[derive(Clone)]
pub(crate) struct Identity {
    name: String,
    keychain: Option<PathBuf>,
}

impl Identity {
    pub(crate) fn named(name: &str) -> Self {
        Self {
            name: name.into(),
            keychain: None,
        }
    }

    pub(crate) fn ad_hoc() -> Self {
        Self::named("-")
    }

    pub(crate) fn sign(&self) -> Command {
        let mut c = cmd("codesign");
        c.args(["--force", "--sign", &self.name]);
        if let Some(keychain) = &self.keychain {
            c.arg("--keychain").arg(keychain);
        }
        c
    }

    fn is_ad_hoc(&self) -> bool {
        self.name == "-"
    }
}

fn pinned(root: &Path) -> Result<String> {
    let path = root.join(PINNED);
    let hash = io(fs::read_to_string(&path), &path)?.trim().to_owned();
    if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{PINNED} holds no SHA-1 of a certificate"));
    }
    Ok(hash.to_ascii_uppercase())
}

/// The certificate of this Mac: the one of the releases, so that a local build and an update can
/// follow each other, or the one a developer made. Ad hoc when there is neither.
pub(super) fn local(root: &Path) -> Identity {
    let known = output(cmd("security").args(["find-identity", "-p", "codesigning"]));
    let known = known.unwrap_or_default();
    if let Ok(hash) = pinned(root)
        && known.contains(&hash)
    {
        return Identity::named(&hash);
    }
    let own = "Agent Watch Developer";
    if known.contains(&format!("\"{own}\"")) {
        return Identity::named(own);
    }
    eprintln!(
        "warning: using ad-hoc signing. macOS permissions will be lost on rebuild. See AGENTS.md."
    );
    Identity::ad_hoc()
}

/// What a release is signed with, and the keychain that has to stay for it.
pub(super) fn of_release(root: &Path) -> Result<(Identity, Option<Keychain>)> {
    let secrets = SECRETS.map(|name| var(name).unwrap_or_default());
    if secrets.iter().all(|s| !s.is_empty()) {
        let [archive, password] = secrets;
        let keychain = Keychain::holding(&decoded(&archive)?, &password)?;
        return Ok((keychain.identity(&pinned(root)?), Some(keychain)));
    }
    if var("GITHUB_ACTIONS").is_ok() {
        return Err(format!("missing {} in CI", SECRETS.join(" or ")));
    }
    Ok((local(root), None))
}

/// Fails unless macOS will know `app` by the certificate of the releases. A build signed otherwise
/// passes only when it was signed so on purpose, on a Mac without that certificate.
pub(super) fn verify(root: &Path, identity: &Identity, app: &Path) -> Result {
    let Some(hash) = pinned(root).ok().filter(|hash| *hash == identity.name) else {
        eprintln!(
            "warning: this build does not carry the certificate of the releases, see docs/distribution.md"
        );
        return Ok(());
    };
    run_cmd(
        cmd("codesign")
            .args(["--verify", "--strict", "-R"])
            .arg(format!(
                "=identifier \"{BUNDLE}\" and certificate leaf = H\"{hash}\""
            ))
            .arg(app),
    )
}

/// Signs a copy of a small program with the certificate from the secrets, before CI spends its
/// time on the checks.
pub(crate) fn check_secrets(root: &Path) -> Result {
    let (identity, _keychain) = of_release(root)?;
    if identity.is_ad_hoc() {
        return Err("no certificate to sign a release with".into());
    }
    trial(&identity)
}

fn trial(identity: &Identity) -> Result {
    let folder = scratch(&std::env::temp_dir())?;
    let program = folder.join("echo");
    let signed = copy(Path::new("/bin/echo"), &program)
        .and_then(|()| run_cmd(identity.sign().arg(&program)))
        .and_then(|()| run_cmd(cmd("codesign").args(["--verify", "--strict"]).arg(&program)));
    io(fs::remove_dir_all(&folder), &folder)?;
    signed
}

/// A keychain with one certificate, apart from the person's own ones, and gone when dropped.
pub(crate) struct Keychain {
    folder: PathBuf,
}

impl Keychain {
    pub(crate) fn holding(archive: &[u8], password: &str) -> Result<Self> {
        let folder = scratch(&std::env::temp_dir())?;
        let made = Self { folder };
        let own = output(&mut cmd("uuidgen"))?;
        let path = made.path();
        for step in [
            &["create-keychain", "-p", &own][..],
            // Without this it locks itself after five minutes, in the middle of a build.
            &["set-keychain-settings"],
            &["unlock-keychain", "-p", &own],
        ] {
            quiet(cmd("security").args(step).arg(&path))?;
        }
        let file = made.folder.join("certificate.p12");
        io(fs::write(&file, archive), &file)?;
        let imported = import(&file, password, &path);
        io(fs::remove_file(&file), &file)?;
        imported?;
        // Without it macOS asks a person whether codesign may use the key.
        quiet(
            cmd("security")
                .args(["set-key-partition-list", "-S", "apple-tool:,apple:"])
                .args(["-s", "-k", &own])
                .arg(&path),
        )?;
        if !told_by_path()? {
            let listed = output(cmd("security").args(["list-keychains", "-d", "user"]))?;
            let listed = listed.lines().map(|line| line.trim().trim_matches('"'));
            // Deleting the keychain takes it off the list again.
            quiet(
                cmd("security")
                    .args(["list-keychains", "-d", "user", "-s"])
                    .args(listed)
                    .arg(&path),
            )?;
        }
        Ok(made)
    }

    fn path(&self) -> PathBuf {
        self.folder.join("release.keychain-db")
    }

    pub(crate) fn identity(&self, hash: &str) -> Identity {
        Identity {
            name: hash.into(),
            keychain: Some(self.path()),
        }
    }
}

impl Drop for Keychain {
    fn drop(&mut self) {
        let _ = quiet(cmd("security").arg("delete-keychain").arg(self.path()));
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// Whether `codesign` finds a certificate in a keychain it is told the path of. Before macOS 27 the
/// keychain has to be on the person's list too. Measured on macOS 26.6.2: `no identity found`, and
/// signed once it was on the list. Measured on macOS 27.3.1: signed without it.
fn told_by_path() -> Result<bool> {
    let version = output(cmd("sw_vers").arg("-productVersion"))?;
    let major = version
        .split('.')
        .next()
        .and_then(|n| n.parse::<u32>().ok());
    Ok(major.is_some_and(|major| major >= 27))
}

/// Runs a step whose arguments hold a password: a failure names the step alone.
fn quiet(command: &mut Command) -> Result {
    let step = command.get_args().next().unwrap_or_default().to_owned();
    let done = command
        .output()
        .map_err(|e| format!("{}: {e}", step.display()))?;
    if done.status.success() {
        return Ok(());
    }
    Err(format!(
        "{}: {}",
        step.display(),
        String::from_utf8_lossy(&done.stderr).trim()
    ))
}

fn import(file: &Path, password: &str, keychain: &Path) -> Result {
    quiet(
        cmd("security")
            .arg("import")
            .arg(file)
            .arg("-k")
            .arg(keychain)
            .args(["-f", "pkcs12", "-P", password, "-T", "/usr/bin/codesign"]),
    )
}

/// A certificate with its key, made here and signed by itself.
pub(crate) struct Certificate {
    pub(crate) archive: Vec<u8>,
    pub(crate) password: String,
    pub(crate) hash: String,
}

impl Certificate {
    pub(crate) fn new(name: &str, days: u32) -> Result<Self> {
        let folder = scratch(&std::env::temp_dir())?;
        let made = Self::made_in(&folder, name, days);
        // It holds the key in the clear.
        io(fs::remove_dir_all(&folder), &folder)?;
        made
    }

    fn made_in(folder: &Path, name: &str, days: u32) -> Result<Self> {
        let config = folder.join("certificate.cnf");
        let text = format!(
            "[req]\ndistinguished_name=name\nprompt=no\nx509_extensions=usage\n[name]\nCN={name}\n\
             [usage]\nbasicConstraints=critical,CA:false\nkeyUsage=critical,digitalSignature\n\
             extendedKeyUsage=critical,codeSigning\n"
        );
        io(fs::write(&config, text), &config)?;
        let (key, certificate) = (folder.join("key.pem"), folder.join("certificate.pem"));
        // The system's own: `security` cannot read what a newer OpenSSL writes by default.
        let openssl = || cmd("/usr/bin/openssl");
        quiet(
            openssl()
                .args(["req", "-x509", "-newkey", "rsa:3072", "-nodes", "-days"])
                .arg(days.to_string())
                .arg("-config")
                .arg(&config)
                .arg("-keyout")
                .arg(&key)
                .arg("-out")
                .arg(&certificate),
        )?;
        let password = output(&mut cmd("uuidgen"))?;
        let archive = folder.join("certificate.p12");
        quiet(
            openssl()
                .args(["pkcs12", "-export", "-passout", "env:ARCHIVE_PASSWORD"])
                .env("ARCHIVE_PASSWORD", &password)
                .args(["-name", name, "-inkey"])
                .arg(&key)
                .arg("-in")
                .arg(&certificate)
                .arg("-out")
                .arg(&archive),
        )?;
        let print = output(
            openssl()
                .args(["x509", "-noout", "-fingerprint", "-sha1", "-in"])
                .arg(&certificate),
        )?;
        let hash = print.rsplit('=').next().unwrap_or_default();
        Ok(Self {
            archive: io(fs::read(&archive), &archive)?,
            password,
            hash: hash.replace(':', ""),
        })
    }
}

fn piped(command: &mut Command, input: &[u8]) -> Result<Vec<u8>> {
    let name = command.get_program().to_owned();
    let failed = |e: std::io::Error| format!("{}: {e}", name.display());
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let mut stdin = child.stdin.take().ok_or("no input to write to")?;
    // Read while it is written: a pipe holds less than an archive.
    let (written, done) = std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let done = child.wait_with_output();
        (writer.join(), done)
    });
    let done = done.map_err(failed)?;
    if !done.status.success() {
        return Err(format!("{}: {}", name.display(), done.status));
    }
    written
        .map_err(|_| "the input was not written")?
        .map_err(failed)?;
    Ok(done.stdout)
}

fn decoded(text: &str) -> Result<Vec<u8>> {
    piped(cmd("base64").arg("-D"), text.as_bytes())
}

/// Makes the certificate of the releases, once for many years: into the keychain of the person who
/// runs it, into the secrets of the repository, and its hash into the file that pins it.
pub(super) fn create(root: &Path, replace: bool) -> Result {
    if root.join(PINNED).exists() && !replace {
        return Err(format!(
            "{PINNED} names a certificate already. With another one every installed copy loses its \
             macOS permissions once; to do it all the same, add --replace"
        ));
    }
    let secret = |name: &str, value: &[u8]| {
        piped(
            cmd("gh").args(["secret", "set", name, "--repo", distribution::REPO]),
            value,
        )
        .map(|_| ())
    };
    let known = output(cmd("gh").args(["secret", "list", "--repo", distribution::REPO]))?;
    if known.contains(SECRETS[0]) && !replace {
        return Err(format!(
            "{} is set already, although {PINNED} is missing here: update this checkout, or replace \
             the certificate with --replace",
            SECRETS[0]
        ));
    }
    let made = Certificate::new(NAME, 20 * 365)?;
    let keychain = output(cmd("security").arg("default-keychain"))?;
    let keychain = PathBuf::from(keychain.trim().trim_matches('"'));
    let folder = scratch(&std::env::temp_dir())?;
    let file = folder.join("certificate.p12");
    let imported = io(fs::write(&file, &made.archive), &file)
        .and_then(|()| import(&file, &made.password, &keychain));
    io(fs::remove_dir_all(&folder), &folder)?;
    imported?;
    println!("macOS now asks whether codesign may use the new key: choose Always Allow.");
    trial(&Identity::named(&made.hash))?;
    let text = piped(&mut cmd("base64"), &made.archive)?;
    secret(SECRETS[0], text.trim_ascii())?;
    secret(SECRETS[1], made.password.as_bytes())?;
    let path = root.join(PINNED);
    io(fs::write(&path, format!("{}\n", made.hash)), &path)?;
    println!("Certificate \"{NAME}\" {}. Commit {PINNED}.", made.hash);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn requirement(program: &Path) -> String {
        output(cmd("codesign").args(["-d", "-r-"]).arg(program)).unwrap()
    }

    #[test]
    fn a_certificate_from_the_secrets_signs_and_leaves_the_persons_keychains_as_they_were() {
        let keychains = || output(cmd("security").arg("list-keychains")).unwrap();
        let before = keychains();
        let made = Certificate::new("Agent Watch Test", 2).unwrap();
        let text = piped(&mut cmd("base64"), &made.archive).unwrap();
        let archive = decoded(std::str::from_utf8(&text).unwrap()).unwrap();
        assert_eq!(archive, made.archive);
        let keychain = Keychain::holding(&archive, &made.password).unwrap();
        assert_eq!(keychains() == before, told_by_path().unwrap());

        let folder = scratch(&std::env::temp_dir()).unwrap();
        let mut seen = Vec::new();
        // Two builds with another content: macOS knows both by the same words.
        for (name, original) in [("one", "/bin/echo"), ("two", "/bin/cat")] {
            let program = folder.join(name).join("program");
            dirs(program.parent().unwrap()).unwrap();
            copy(Path::new(original), &program).unwrap();
            run_cmd(keychain.identity(&made.hash).sign().arg(&program)).unwrap();
            seen.push(requirement(&program));
        }
        let path = keychain.path();
        // A certificate the archive does not hold is no reason to sign with the one it does.
        let other = keychain.identity("00000000000000000000000000000000000000AA");
        assert!(trial(&other).is_err());
        drop(keychain);
        fs::remove_dir_all(&folder).unwrap();

        assert_eq!(seen[0], seen[1]);
        assert!(
            seen[0].contains(&format!("H\"{}\"", made.hash.to_lowercase())),
            "{}",
            seen[0]
        );
        assert!(!path.exists());
        assert_eq!(keychains(), before);
    }

    #[test]
    fn a_wrong_password_is_not_repeated_in_the_error() {
        let made = Certificate::new("Agent Watch Test", 2).unwrap();
        let error = Keychain::holding(&made.archive, "not-the-password")
            .err()
            .unwrap();
        assert!(error.starts_with("import: "), "{error}");
        assert!(!error.contains("not-the-password"), "{error}");
    }
}
