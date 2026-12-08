use crate::confirmation::Form;
use crate::process::{self, Cancellation};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::process::Command;
use std::time::Instant;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub message: String,
    pub schema: Value,
    /// The executor read it from the rules file; the window never reads that file itself.
    /// Absent means false, the window of ADR-0035; only Windows reads it (ADR-0037).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub accepts_program_input: bool,
}

/// The request the executor hands its window process.
fn request(form: Form) -> Request {
    Request {
        message: form.message,
        schema: form.schema,
        accepts_program_input: form.window_accepts_program_input,
    }
}

pub fn confirm(form: Form, cancel: &Cancellation, deadline: Instant) -> Result<Value, String> {
    let executable =
        std::env::current_exe().map_err(|_| "The confirmation program is unavailable.")?;
    let request = serde_json::to_string(&request(form))
        .map_err(|_| "The confirmation could not be prepared.")?;
    let mut command = Command::new(executable);
    command.args(["--confirmation-window", &request]);
    obtain(&mut command, cancel, deadline)
}

fn obtain(
    command: &mut Command,
    cancel: &Cancellation,
    deadline: Instant,
) -> Result<Value, String> {
    match process::run(command, cancel, deadline, deadline) {
        Ok(output) if output.status.success() && output.stdout.trim().is_empty() => {
            Err("The confirmation window was closed without approval.".into())
        }
        Ok(output) if output.status.success() => serde_json::from_str(&output.stdout)
            .map_err(|_| "The confirmation window returned an invalid answer.".into()),
        Ok(_) => Err("The confirmation window could not finish.".into()),
        Err(process::RunError::NotStarted(_) | process::RunError::SpawnFailed(_)) => {
            Err("The confirmation window could not open or the request was cancelled.".into())
        }
        Err(process::RunError::Interrupted(_)) => {
            Err("The confirmation window was cancelled or expired.".into())
        }
    }
}

/// What a confirmation window shows, the same on every system.
#[cfg_attr(not(any(target_os = "macos", windows, test)), expect(dead_code))]
pub struct Prompt {
    pub title: &'static str,
    pub heading: String,
    pub detail: String,
    /// The label of the repository name field; a window without it is one press.
    pub field: Option<String>,
    pub placeholder: &'static str,
    pub stop: &'static str,
    pub proceed: String,
}

#[cfg_attr(not(any(target_os = "macos", windows, test)), expect(dead_code))]
fn prompt(request: &Request) -> Result<Prompt, String> {
    let (heading, detail) = request
        .message
        .split_once("\n\n")
        .ok_or("Invalid window text.")?;
    let name = request.schema["properties"].get("repository_name");
    let field = name
        .map(|property| property["title"].as_str().ok_or("Invalid name field."))
        .transpose()?;
    let proceed = if name.is_some() {
        "Выполнить"
    } else {
        request.schema["properties"]["decision"]["oneOf"]
            .as_array()
            .and_then(|choices| choices.iter().find(|choice| choice["const"] == "continue"))
            .and_then(|choice| choice["title"].as_str())
            .ok_or("Invalid risk choice.")?
    };
    Ok(Prompt {
        title: "Agent Watch — подтверждение операции",
        heading: heading.into(),
        detail: detail.into(),
        field: field.map(Into::into),
        placeholder: "Имя репозитория",
        stop: "Отменить всю операцию",
        proceed: proceed.into(),
    })
}

/// What the person did with a window.
#[cfg_attr(not(any(target_os = "macos", windows, test)), expect(dead_code))]
pub enum Choice {
    /// The operation was stopped, or the window ended without the permission being pressed.
    Stop,
    /// The permission was pressed, with the name typed into the field if the window had one.
    Proceed { name: Option<String> },
}

/// The answer a window gives, in the shape the server reads from a client's form.
#[cfg_attr(not(any(target_os = "macos", windows, test)), expect(dead_code))]
fn answer(choice: Choice) -> Value {
    match choice {
        Choice::Stop => serde_json::json!({"action":"decline"}),
        Choice::Proceed { name: None } => {
            serde_json::json!({"action":"accept","content":{"decision":"continue"}})
        }
        Choice::Proceed { name: Some(name) } => {
            serde_json::json!({"action":"accept","content":{"repository_name":name}})
        }
    }
}

/// Show a native window in a short-lived child of the MCP server.
///
/// # Errors
/// Returns an error for an invalid request or an unavailable graphical session.
pub fn show(request: &str) -> Result<Value, String> {
    let request: Request = serde_json::from_str(request).map_err(|_| "Invalid window request.")?;
    if request.message.len() > 32_768 || request.schema.to_string().len() > 8192 {
        return Err("The window request is too large.".into());
    }
    #[cfg(target_os = "macos")]
    {
        appkit::show(&prompt(&request)?).map(answer)
    }
    // The child runs in the job of the process that asked, so the window goes with it
    // (ADR-0031); it never runs Git.
    #[cfg(windows)]
    {
        crate::system::confirmation_dialog(&prompt(&request)?, request.accepts_program_input)
            .map(answer)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = request;
        Err("Native confirmation windows require macOS or Windows.".into())
    }
}

#[cfg(target_os = "macos")]
mod appkit {
    use super::{Choice, Prompt};
    use muda::{Menu, PredefinedMenuItem, Submenu};
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAlert, NSAlertSecondButtonReturn, NSAlertStyle, NSApplication,
        NSApplicationActivationPolicy, NSTextField,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    pub fn show(prompt: &Prompt) -> Result<Choice, String> {
        let parent = nix::unistd::getppid();
        if parent.as_raw() <= 1 {
            return Err("The requesting server is no longer running.".into());
        }
        // SIGKILL cannot run the server's cleanup. An orphan window must not
        // stay actionable after that server is gone; this child never runs Git.
        std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
            loop {
                if nix::unistd::getppid() != parent || std::time::Instant::now() >= deadline {
                    std::process::exit(1);
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        let mtm = MainThreadMarker::new().ok_or("The window requires the main thread.")?;
        let app = NSApplication::sharedApplication(mtm);
        // A helper inside an LSUIElement bundle already starts as an accessory.
        // AppKit can return false when asked to select its current policy.
        if app.activationPolicy() != NSApplicationActivationPolicy::Accessory
            && !app.setActivationPolicy(NSApplicationActivationPolicy::Accessory)
        {
            return Err("The graphical session is unavailable.".into());
        }
        // A standalone AppKit process has no default Edit menu. Standard menu
        // actions route Command-C/V/X/A to the focused field without inspecting
        // the clipboard or introducing custom approval shortcuts.
        let application = Submenu::with_items(
            "Agent Watch",
            true,
            &[&PredefinedMenuItem::quit(Some("Отменить и закрыть"))],
        )
        .map_err(|_| "The application menu could not be created.")?;
        let edit = Submenu::with_items(
            "Правка",
            true,
            &[
                &PredefinedMenuItem::cut(Some("Вырезать")),
                &PredefinedMenuItem::copy(Some("Копировать")),
                &PredefinedMenuItem::paste(Some("Вставить")),
                &PredefinedMenuItem::select_all(Some("Выделить всё")),
            ],
        )
        .map_err(|_| "The edit menu could not be created.")?;
        let menu = Menu::with_items(&[&application, &edit])
            .map_err(|_| "The window menu could not be created.")?;
        menu.init_for_nsapp();
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Warning);
        alert.setMessageText(&NSString::from_str(&prompt.heading));
        let detail = &prompt.detail;
        let field = if let Some(label) = &prompt.field {
            alert.setInformativeText(&NSString::from_str(&format!("{detail}\n\n{label}")));
            let field = NSTextField::initWithFrame(
                NSTextField::alloc(mtm),
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(420., 26.)),
            );
            field.setStringValue(&NSString::from_str(""));
            field.setPlaceholderString(Some(&NSString::from_str(prompt.placeholder)));
            alert.setAccessoryView(Some(&field));
            Some(field)
        } else {
            alert.setInformativeText(&NSString::from_str(detail));
            None
        };
        let stop = alert.addButtonWithTitle(&NSString::from_str(prompt.stop));
        stop.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        let proceed = alert.addButtonWithTitle(&NSString::from_str(&prompt.proceed));
        proceed.setKeyEquivalent(&NSString::from_str(""));
        alert.window().setTitle(&NSString::from_str(prompt.title));
        // AppKit otherwise ignores Quit during a modal alert. This child owns
        // no Git operation; exiting without an answer must cancel the request.
        alert
            .window()
            .setPreventsApplicationTerminationWhenModal(false);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        if let Some(field) = &field {
            alert.window().makeFirstResponder(Some(field));
        }
        if alert.runModal() != NSAlertSecondButtonReturn {
            return Ok(Choice::Stop);
        }
        Ok(Choice::Proceed {
            name: field.map(|field| field.stringValue().to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::tests::{assert_gone, folder, helper_command};
    use std::time::Duration;

    /// A request shaped as `confirmation.rs` shapes its forms.
    fn request(schema: Value) -> Request {
        Request {
            message: "Шаг 1 из 2: Основная ветка\n\nОбновить ветку «main»\n\nДалее.".into(),
            schema,
            accepts_program_input: false,
        }
    }

    /// The setting the executor read reaches the window process in its request, and a request
    /// without it, such as one written before ADR-0037, keeps the window closed to programs.
    #[test]
    fn program_input_reaches_the_window_only_when_the_rules_turn_it_on() {
        for open in [false, true] {
            let sent = super::request(Form {
                message: "a\n\nb".into(),
                schema: serde_json::json!({"properties":{}}),
                window_accepts_program_input: open,
            });
            assert_eq!(sent.accepts_program_input, open);
            let text = serde_json::to_string(&sent).unwrap();
            assert_eq!(text.contains("accepts_program_input"), open, "{text}");
            let read: Request = serde_json::from_str(&text).unwrap();
            assert_eq!(read.accepts_program_input, open, "{text}");
        }
        let without: Request = serde_json::from_str(r#"{"message":"a","schema":{}}"#).unwrap();
        assert!(!without.accepts_program_input);
        assert!(
            serde_json::from_str::<Request>(
                r#"{"message":"a","schema":{},"accepts_program_input":"yes"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn a_risk_window_is_one_press_named_after_its_permission() {
        let shown = prompt(&request(
            serde_json::json!({"properties":{"decision":{"oneOf":[
                {"const":"stop","title":"Отменить всю операцию"},
                {"const":"continue","title":"Разрешить изменение основной ветки"}
            ]}}}),
        ))
        .unwrap();
        assert_eq!(shown.heading, "Шаг 1 из 2: Основная ветка");
        assert_eq!(shown.detail, "Обновить ветку «main»\n\nДалее.");
        assert!(shown.field.is_none());
        assert_eq!(shown.proceed, "Разрешить изменение основной ветки");
        assert_eq!(shown.stop, "Отменить всю операцию");
    }

    #[test]
    fn the_last_window_asks_for_the_repository_name() {
        let shown = prompt(&request(
            serde_json::json!({"properties":{"repository_name":{
                "type":"string","title":"Для выполнения введите: example"
            }}}),
        ))
        .unwrap();
        assert_eq!(
            shown.field.as_deref(),
            Some("Для выполнения введите: example")
        );
        assert_eq!(shown.proceed, "Выполнить");
    }

    #[test]
    fn a_request_without_its_parts_opens_no_window() {
        for (message, schema) in [
            ("no blank line", serde_json::json!({"properties":{}})),
            (
                "a\n\nb",
                serde_json::json!({"properties":{"repository_name":{}}}),
            ),
            (
                "a\n\nb",
                serde_json::json!({"properties":{"decision":{"enum":["stop","continue"]}}}),
            ),
        ] {
            let request = Request {
                message: message.into(),
                schema,
                accepts_program_input: false,
            };
            assert!(prompt(&request).is_err(), "{message}");
        }
    }

    #[test]
    fn each_choice_gives_the_answer_the_server_reads() {
        assert_eq!(
            answer(Choice::Stop),
            serde_json::json!({"action":"decline"})
        );
        assert_eq!(
            answer(Choice::Proceed { name: None }),
            serde_json::json!({"action":"accept","content":{"decision":"continue"}})
        );
        assert_eq!(
            answer(Choice::Proceed {
                name: Some(" example".into())
            }),
            serde_json::json!({"action":"accept","content":{"repository_name":" example"}})
        );
    }

    #[test]
    fn malformed_requests_never_open_a_window() {
        for request in [
            "{}",
            "null",
            "{\"message\":\"x\",\"schema\":{},\"approve\":true}",
        ] {
            assert!(show(request).is_err());
        }
        let oversized = serde_json::json!({"message":"x".repeat(32_769),"schema":{}});
        assert!(show(&oversized.to_string()).is_err());
    }

    /// A window played by the system's shell, for the cases whose whole output matters: the test
    /// binary that plays the longer cases prints a line of its own first.
    fn shell(script: &str) -> Command {
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("cmd.exe");
            command.args(["/d", "/c", script]);
            command
        };
        #[cfg(unix)]
        let mut command = {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", script]);
            command
        };
        command.stdin(std::process::Stdio::null());
        command
    }

    #[test]
    fn failed_or_corrupt_window_output_cannot_authorize_a_push() {
        let mut scripts = vec!["exit 1", "echo not-json", "echo {\"action\":"];
        if cfg!(unix) {
            scripts.push("kill -TERM $$");
        }
        for script in scripts {
            let deadline = Instant::now() + Duration::from_secs(10);
            let answer = obtain(&mut shell(script), &Cancellation::new(), deadline);
            assert!(answer.is_err(), "{script}: {answer:?}");
        }
    }

    #[test]
    fn quitting_the_window_is_reported_as_closed_without_approval() {
        let deadline = Instant::now() + Duration::from_secs(10);
        let error = obtain(&mut shell("exit 0"), &Cancellation::new(), deadline).unwrap_err();
        assert!(error.contains("closed without approval"), "{error}");
    }
    #[test]
    fn cancelled_and_expired_requests_stop_the_window_process() {
        for expire in [false, true] {
            let place = folder("window-lifetime");
            let announced = place.join("window");
            let cancel = Cancellation::new();
            let signal = cancel.clone();
            let ready = announced.clone();
            let cancellation = std::thread::spawn(move || {
                let deadline = Instant::now() + Duration::from_secs(10);
                while !ready.exists() && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if !expire {
                    signal.cancel();
                }
            });
            let started = Instant::now();
            let timeout = if expire {
                Duration::from_secs(5)
            } else {
                Duration::from_secs(20)
            };
            let mut window = helper_command(&format!("sleep:{}", announced.display()));
            assert!(obtain(&mut window, &cancel, started + timeout).is_err());
            cancellation.join().unwrap();
            assert!(started.elapsed() < Duration::from_secs(20));
            assert_gone(&announced);
            let _ = std::fs::remove_dir_all(place);
        }
    }
}
