//! A throwaway macOS in Tart for the checks that press things on a screen, and what those checks
//! share: running commands with a time limit, waiting, reading the report of the guest.
use regex::Regex;
use std::{
    env,
    ffi::OsStr,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) type R<T = ()> = Result<T, String>;

pub(crate) fn checked(command: &mut Command) -> R {
    let name = command.get_program().to_string_lossy().into_owned();
    let status = command.status().map_err(|e| format!("{name}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{name} exited with {status}"))
    }
}
pub(crate) fn output(command: &mut Command) -> R<String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let o = command.output().map_err(|e| format!("{name}: {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "{name}: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    String::from_utf8(o.stdout)
        .map(|s| s.trim_end().to_owned())
        .map_err(|e| e.to_string())
}
pub(crate) fn cmd(program: impl AsRef<OsStr>, args: &[&str]) -> Command {
    let mut c = Command::new(program);
    c.args(args);
    c
}
pub(crate) fn io<T>(result: std::io::Result<T>) -> R<T> {
    result.map_err(|e| e.to_string())
}
pub(crate) fn at(path: &Path) -> R<&str> {
    path.to_str()
        .ok_or_else(|| format!("Unsupported path encoding: {}", path.display()))
}
pub(crate) fn mkdir(path: &Path) -> R {
    io(fs::create_dir_all(path))
}
pub(crate) fn bounded(command: &mut Command, duration: Duration, interrupted: &AtomicBool) -> R {
    let name = command.get_program().to_string_lossy().into_owned();
    let mut child = io(command.spawn())?;
    let deadline = Instant::now() + duration;
    loop {
        if let Some(status) = io(child.try_wait())? {
            return if status.success() {
                Ok(())
            } else {
                Err(format!("{name}: {status}"))
            };
        }
        if Instant::now() >= deadline || interrupted.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{name} interrupted or timed out"));
        }
        thread::sleep(Duration::from_millis(150));
    }
}
pub(crate) struct Machine {
    pub name: String,
    runner: Option<Child>,
}
impl Drop for Machine {
    fn drop(&mut self) {
        let cleanup = AtomicBool::new(false);
        let _ = bounded(
            &mut cmd("tart", &["stop", &self.name]),
            Duration::from_secs(45),
            &cleanup,
        );
        if let Some(r) = &mut self.runner {
            let _ = r.kill();
            let _ = r.wait();
        }
        if let Err(error) = bounded(
            &mut cmd("tart", &["delete", &self.name]),
            Duration::from_secs(60),
            &cleanup,
        ) {
            eprintln!("Could not remove disposable VM {}: {error}", self.name);
        }
    }
}

/// The folder the guest sees the share in.
pub(crate) const MOUNTED: &str = "/Volumes/My Shared Files/aw";

/// The folder of one run, `share` in it what the guest sees. It stays after a run that did not pass.
pub(crate) struct Run {
    pub work: PathBuf,
    pub share: PathBuf,
    golden: String,
    interrupted: Arc<AtomicBool>,
}

impl Run {
    pub fn new(cache: &str) -> R<Self> {
        let golden = env::var("AGENT_WATCH_TEST_VM_BASE").unwrap_or_else(|_| "aw-golden".into());
        checked(cmd("tart", &["get", &golden]).stdout(Stdio::null()))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs();
        let work = PathBuf::from(env::var_os("HOME").ok_or("HOME is missing")?)
            .join("Library/Caches")
            .join(cache)
            .join(format!("{now}-{}", std::process::id()));
        let share = work.join("share");
        mkdir(&share.join("out"))?;
        eprintln!("Files of this run: {}", work.display());
        Ok(Self {
            work,
            share,
            golden,
            interrupted: Arc::default(),
        })
    }

    /// The bundle to check: the one named by the environment, or a debug build of this checkout.
    pub fn bundle(&self, named: &str) -> R<PathBuf> {
        if let Some(existing) = env::var_os(named) {
            let app = PathBuf::from(existing);
            checked(cmd("codesign", &["--verify", "--deep", "--strict"]).arg(&app))?;
            return Ok(app);
        }
        let app = self.work.join("build/AgentWatch.app");
        let log = io(fs::File::create(self.work.join("build.log")))?;
        checked(
            cmd(io(env::current_exe())?, &["build-app", "debug", at(&app)?])
                .env("AGENT_WATCH_SIGNING_IDENTITY", "-")
                .stdout(io(log.try_clone())?)
                .stderr(log),
        )?;
        Ok(app)
    }

    /// Clones the machine, waits for its desktop, runs `args` of this tool in it and prints the
    /// report. With `after_restart` the guest then restarts and runs those, which add to the same
    /// report. The clone is deleted whatever happens.
    pub fn in_machine(
        &self,
        name: &str,
        args: &[&str],
        after_restart: Option<&[&str]>,
        limit: Duration,
    ) -> R {
        checked(
            cmd("swiftc", &["-O", "-target", "arm64-apple-macos14", "-o"])
                .arg(self.share.join("ax"))
                .arg("scripts/update-test/ax.swift"),
        )?;
        io(fs::copy(
            io(env::current_exe())?,
            self.share.join("devtool"),
        ))?;
        // From here on there is a clone to delete; until here a signal just ends the run.
        for signal in [
            signal_hook::consts::SIGINT,
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGHUP,
        ] {
            signal_hook::flag::register(signal, self.interrupted.clone())
                .map_err(|e| e.to_string())?;
        }
        let name = format!("{name}-{}", std::process::id());
        checked(&mut cmd("tart", &["clone", &self.golden, &name]))?;
        let mut vm = Machine {
            name: name.clone(),
            runner: None,
        };
        let log = io(fs::File::create(self.work.join("tart.log")))?;
        // The clone is thrown away, so nothing of its disk has to be safe. Without the cache on this
        // side the signature check of Codex 0.180.0-alpha.5.1 took 494 seconds in the machine while
        // the Mac was busy, and 0.6 with it. Measured on Tart 2.40.1.
        vm.runner = Some(io(Command::new("tart")
            .args(["run", "--no-graphics"])
            .arg("--root-disk-opts=caching=cached,sync=none")
            .arg(format!("--dir=aw:{}", self.share.display()))
            .arg(&name)
            .stdout(io(log.try_clone())?)
            .stderr(log)
            .spawn())?);
        self.desktop(&mut vm)?;
        let deadline = Instant::now() + limit;
        let guest = |args: &[&str]| {
            let mut c = cmd("tart", &["exec", &name]);
            c.arg(format!("{MOUNTED}/devtool")).args(args);
            let left = deadline.saturating_duration_since(Instant::now());
            bounded(&mut c, left, &self.interrupted)
        };
        let mut result = guest(args);
        if let (Ok(()), Some(args)) = (&result, after_restart) {
            // The report already holds what passed before, so it is no proof for this part.
            let written = || fs::read_to_string(self.share.join("out/result.txt")).map(|r| r.len());
            let before = written().unwrap_or(0);
            result = self
                .restart(&mut vm)
                .and_then(|()| guest(args))
                .and_then(|()| {
                    if written().unwrap_or(0) > before {
                        Ok(())
                    } else {
                        Err("The guest reported nothing after its restart".into())
                    }
                });
        }
        let report = fs::read_to_string(self.share.join("out/result.txt")).map_err(|err| {
            format!(
                "Guest produced no report ({err}). {}. See {}",
                result
                    .as_ref()
                    .err()
                    .map(String::as_str)
                    .unwrap_or("Guest exited"),
                self.work.display()
            )
        })?;
        print!("{report}");
        result.map_err(|e| format!("{e}; see {}", self.work.display()))?;
        if report.is_empty() || report.lines().any(|l| l.contains(" FAILED")) {
            return Err(format!("The check failed; see {}", self.work.display()));
        }
        Ok(())
    }

    /// Nobody needs the files of a run that passed.
    pub fn passed(self) -> R {
        checked(Command::new("/usr/bin/trash").arg(&self.work))
    }

    fn restart(&self, vm: &mut Machine) -> R {
        // Bounded: a guest on its way down may take a call and never answer it.
        let asked = |vm: &Machine, args: &[&str]| -> R<String> {
            let answer = self.work.join("guest-restart.txt");
            let mut c = cmd("tart", &["exec", &vm.name]);
            c.args(args)
                .stdout(io(fs::File::create(&answer))?)
                .stderr(Stdio::null());
            bounded(&mut c, Duration::from_secs(30), &self.interrupted)?;
            io(fs::read_to_string(&answer))
        };
        let booted = |vm: &Machine| asked(vm, &["sysctl", "-n", "kern.bootsessionuuid"]);
        let mut before = Err("The guest was not asked".to_owned());
        wait(120, || {
            before = booted(vm);
            before.is_ok() || self.interrupted.load(Ordering::Relaxed)
        })
        .map_err(|e| format!("The guest did not name its start: {e}"))?;
        let before = before?;
        // The connection goes with the guest, so how this ends says nothing.
        let _ = bounded(
            &mut cmd(
                "tart",
                &[
                    "exec",
                    &vm.name,
                    "sudo",
                    "-n",
                    "/sbin/shutdown",
                    "-r",
                    "now",
                ],
            ),
            Duration::from_secs(60),
            &self.interrupted,
        );
        wait(300, || {
            self.interrupted.load(Ordering::Relaxed) || booted(vm).is_ok_and(|now| now != before)
        })
        .map_err(|e| format!("The guest did not restart: {e}"))?;
        self.desktop(vm)?;
        let tool = format!("{MOUNTED}/devtool");
        wait(120, || {
            self.interrupted.load(Ordering::Relaxed) || asked(vm, &["test", "-x", &tool]).is_ok()
        })
        .map_err(|e| format!("The shared folder did not come back: {e}"))
    }

    fn desktop(&self, vm: &mut Machine) -> R {
        // A machine alone is up in well under a minute; beside another one it took longer than three.
        let deadline = Instant::now() + Duration::from_secs(1200);
        loop {
            if self.interrupted.load(Ordering::Relaxed) {
                return Err("Interrupted".into());
            }
            if let Some(runner) = vm.runner.as_mut()
                && let Some(status) = io(runner.try_wait())?
            {
                return Err(format!(
                    "Tart stopped before graphical login ({status}). See {}/tart.log",
                    self.work.display()
                ));
            }
            if bounded(
                cmd("tart", &["exec", &vm.name, "pgrep", "-x", "Dock"])
                    .stdout(Stdio::null())
                    .stderr(io(fs::File::create(self.work.join("guest-login.log")))?),
                Duration::from_secs(30),
                &self.interrupted,
            )
            .is_ok()
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "The guest did not report a running Dock within 1200 seconds. See {}/guest-login.log",
                    self.work.display()
                ));
            }
            thread::sleep(Duration::from_secs(2));
        }
        thread::sleep(Duration::from_secs(5));
        Ok(())
    }
}

/// Refuses outside a virtual machine: these checks take over the screen and the agents' files.
pub(crate) fn only_in_a_machine(command: &str) -> R {
    if output(&mut cmd("sysctl", &["-n", "kern.hv_vmm_present"]))? != "1" {
        return Err(format!(
            "Run {command} only inside the disposable macOS guest"
        ));
    }
    Ok(())
}

/// What the guest writes for the host: a line for each case.
pub(crate) struct Report {
    file: fs::File,
    pub failed: bool,
}

impl Report {
    pub fn new(out: &Path) -> R<Self> {
        Ok(Self {
            file: io(fs::File::create(out.join("result.txt")))?,
            failed: false,
        })
    }
    /// Goes on with the report of the time before the restart.
    pub fn again(out: &Path) -> R<Self> {
        let file = fs::OpenOptions::new()
            .append(true)
            .open(out.join("result.txt"));
        Ok(Self {
            file: io(file)?,
            failed: false,
        })
    }
    pub fn record(&mut self, case: &str, status: R) -> R {
        if let Err(error) = status {
            self.failed = true;
            io(writeln!(self.file, "{case} FAILED — {error}"))?;
        } else {
            io(writeln!(self.file, "{case} passed"))?;
        }
        io(self.file.flush())
    }
}

pub(crate) fn regex(pattern: &str) -> R<Regex> {
    Regex::new(&format!("(?i){pattern}")).map_err(|e| e.to_string())
}
pub(crate) fn wait(seconds: u64, mut predicate: impl FnMut() -> bool) -> R {
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        if predicate() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(500));
    }
    Err(format!("Timed out after {seconds} seconds"))
}
/// The words in an app's windows, and whether the app answered every question about them. What was
/// read still counts when it did not; what is missing then says nothing.
pub(crate) fn window_text(ax: &Path, pid: &str) -> (String, bool) {
    cmd(ax, &["text", pid])
        .output()
        .map(|o| {
            let text = String::from_utf8_lossy(&o.stdout).into_owned();
            (text, o.status.success())
        })
        .unwrap_or_default()
}
/// Fails when the windows say it, or when the app never answered in full.
pub(crate) fn absent(ax: &Path, pid: &str, pattern: &Regex) -> R {
    let mut says = false;
    wait(45, || {
        let (text, whole) = window_text(ax, pid);
        says = pattern.is_match(&text);
        says || whole
    })
    .map_err(|_| format!("Whether the window says “{pattern}” is not known: no answer"))?;
    if says {
        return Err(format!("The window says “{pattern}”"));
    }
    Ok(())
}
/// The process that runs `program`, by its whole path.
pub(crate) fn pid_of(program: &Path) -> Option<String> {
    output(&mut cmd("ps", &["-axo", "pid=,comm="]))
        .ok()?
        .lines()
        .find_map(|line| {
            let (pid, path) = line.trim().split_once(char::is_whitespace)?;
            (path.trim() == program.to_str()?).then(|| pid.to_owned())
        })
}
