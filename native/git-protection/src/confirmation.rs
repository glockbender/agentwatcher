use crate::domain::{Plan, Risk};
use crate::levels::Operation;
use serde_json::{Value, json};

pub struct Form {
    pub message: String,
    pub schema: Value,
    /// Only the Windows window reads it (ADR-0037); a client's form has nothing to open.
    pub window_accepts_program_input: bool,
}

fn reference_name(plan: &Plan) -> &str {
    plan.destination
        .strip_prefix("refs/heads/")
        .or_else(|| plan.destination.strip_prefix("refs/tags/"))
        .unwrap_or(&plan.destination)
}

fn action(plan: &Plan) -> String {
    let name = reference_name(plan);
    let target = if plan.destination.starts_with("refs/heads/") {
        "ветку"
    } else {
        "метку"
    };
    if plan.delete {
        format!("Удалить {target} «{name}»")
    } else if plan.old.is_empty() {
        format!("Создать {target} «{name}»")
    } else if plan.risks.contains(&Risk::ForceUpdate) {
        format!("Принудительно обновить {target} «{name}»")
    } else {
        format!("Обновить {target} «{name}»")
    }
}

fn context(plan: &Plan) -> String {
    let location = if crate::domain::on_this_computer(&plan.url) {
        "на этом компьютере"
    } else {
        &plan.url
    };
    let reason = plan
        .reason
        .as_ref()
        .map_or_else(String::new, |reason| format!("\nЦель запроса: {reason}"));
    let kind = plan
        .branch_type
        .as_ref()
        .map_or_else(String::new, |kind| format!("\nТип ветки: {kind}"));
    format!(
        "Репозиторий: {}\nНазначение: {location}{kind}{reason}",
        plan.name
    )
}

fn risk_heading(plan: &Plan, risk: Risk) -> &'static str {
    match risk {
        Risk::PushBranch => "Отправка в ветку",
        Risk::ProtectedBranch => "Основная ветка",
        Risk::ForceUpdate if plan.destination.starts_with("refs/tags/") => "Замена версии метки",
        Risk::ForceUpdate => "Принудительная отправка",
        Risk::DeleteBranch => "Удаление ветки",
        Risk::DeleteProtectedBranch => "Удаление защищённой ветки",
        Risk::DeleteTag => "Удаление метки",
    }
}

pub fn risk_form(plan: &Plan, risk: Risk, index: usize, titled_choices: bool) -> Form {
    let name = reference_name(plan);
    let heading = risk_heading(plan, risk);
    let (consequence, permission) = match risk {
        Risk::PushBranch => (
            format!("Изменения будут отправлены в ветку «{name}» на сервере."),
            "Отправить изменения",
        ),
        Risk::ProtectedBranch => (
            format!("Изменение основной ветки «{name}» может затронуть работу других участников."),
            "Разрешить изменение основной ветки",
        ),
        Risk::ForceUpdate if plan.old.is_empty() => (
            format!(
                "Запрошена принудительная отправка. Ветки или метки «{name}» в назначении пока нет. Если она появится до отправки, операция остановится без её изменения."
            ),
            "Разрешить принудительную отправку",
        ),
        Risk::ForceUpdate if plan.destination.starts_with("refs/tags/") => (
            format!("Разрешается заменить версию кода, на которую указывает метка «{name}»."),
            "Разрешить замену версии метки",
        ),
        Risk::ForceUpdate => (
            format!(
                "Разрешается перезаписать историю ветки «{name}». Коммиты, которые есть только в назначении, могут исчезнуть из истории этой ветки."
            ),
            "Разрешить перезапись истории",
        ),
        Risk::DeleteBranch | Risk::DeleteProtectedBranch => (
            format!(
                "В назначении исчезнет ветка «{name}». Локальные копии ветки у участников сохранятся."
            ),
            if risk == Risk::DeleteProtectedBranch {
                "Разрешить удаление защищённой ветки"
            } else {
                "Удалить ветку"
            },
        ),
        Risk::DeleteTag => (
            format!(
                "В назначении исчезнет метка «{name}» — имя, указывающее на версию кода. Копии метки у участников сохранятся."
            ),
            "Разрешить удаление метки",
        ),
    };
    let single_click = plan.single_click();
    // The button of a single window runs the push, so it names the push, not a permission.
    let permission = if single_click && risk == Risk::ForceUpdate {
        "Перезаписать историю ветки"
    } else {
        permission
    };
    let total = plan.risks.len() + usize::from(!single_click);
    let next = if single_click {
        format!(
            "Кнопка «{permission}» выполнит операцию. При отмене появится команда для ручного запуска."
        )
    } else if index + 1 == plan.risks.len() {
        "На этом шаге ничего не меняется. Далее: последний шаг с вводом имени репозитория.".into()
    } else {
        "На этом шаге ничего не меняется. Далее: отдельное подтверждение следующего риска.".into()
    };
    let title = match (single_click, plan.operation) {
        (true, Operation::Delete) => "Удалить ветку?",
        (true, Operation::ForcePush) => "Перезаписать историю ветки?",
        (true, Operation::Push) => "Отправить изменения?",
        (false, _) => "Можно продолжить?",
    };
    let mut decision = json!({"type":"string","title":title});
    if titled_choices {
        decision["oneOf"] = json!([
            {"const":"stop","title":"Отменить всю операцию"},
            {"const":"continue","title":permission}
        ]);
    } else {
        // Older clients cannot label choices separately from their wire values.
        decision["enum"] = json!(["stop", "continue"]);
        decision["description"] = json!(format!(
            "stop — отменить всю операцию. continue — {permission}."
        ));
    }
    // A single window is also the last one, so it carries what the final step would show.
    let address = if single_click {
        format!("{}{}", version(plan), local_address(plan))
    } else {
        String::new()
    };
    Form {
        message: format!(
            "Шаг {} из {total}: {heading}\n\n{}\n{}{address}\n\n{consequence}\n\n{next}",
            index + 1,
            action(plan),
            context(plan),
        ),
        schema: json!({"type":"object","properties":{"decision":decision},"required":["decision"]}),
        window_accepts_program_input: plan.window_accepts_program_input,
    }
}

fn local_address(plan: &Plan) -> String {
    if crate::domain::on_this_computer(&plan.url) {
        format!("\nАдрес назначения: {}", plan.url)
    } else {
        String::new()
    }
}

fn version(plan: &Plan) -> String {
    if plan.delete {
        String::new()
    } else {
        format!("\nВерсия кода: {} ({})", plan.source, &plan.new[..12])
    }
}

pub fn execution_form(plan: &Plan) -> Form {
    let total = plan.risks.len() + 1;
    let version = version(plan);
    let address = local_address(plan);
    Form {
        message: format!(
            "Шаг {total} из {total}: выполнить операцию\n\n{}\n{}{version}{address}\n\nПосле отправки этой формы операция выполнится один раз. При отказе изменений не будет; появится команда для ручного запуска.",
            action(plan),
            context(plan),
        ),
        schema: json!({"type":"object","properties":{"repository_name":{"type":"string","title":format!("Для выполнения введите: {}",plan.name),"description":"Введите имя репозитория точно, без пробелов в начале и конце.","minLength":1}},"required":["repository_name"]}),
        window_accepts_program_input: plan.window_accepts_program_input,
    }
}
