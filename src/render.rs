use crate::brief::Brief;
use crate::model::Source;
use std::fmt::Write;

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn details(s: &Source) -> impl Iterator<Item = (&'static str, &str)> {
    [
        ("Описание", &s.description),
        ("Действие", &s.action),
        ("Решение", &s.solution),
        ("Результат", &s.result),
    ]
    .into_iter()
    .filter_map(|(label, value)| {
        value
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .map(|v| (label, v))
    })
}

fn example_key(kind: &str, id: u64) -> String {
    format!("{}-{id}", escape(kind))
}

pub fn html(b: &Brief<'_>) -> String {
    html_localized(b, false)
}

pub fn html_localized(b: &Brief<'_>, english: bool) -> String {
    let ui = |ru: &'static str, en: &'static str| if english { en } else { ru };
    let language = ui("ru", "en");
    let title = escape(&b.vacancy.title);
    let mut out = format!(
        r#"<!doctype html><html lang="{language}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title} · CareerAssist</title><style>{}</style></head><body><header><span aria-hidden="true" class="mark"></span>CareerAssist</header><main>"#,
        include_str!("report.css")
    );
    if let Some(company) = &b.vacancy.company {
        write!(out, "<p class=company>{}</p>", escape(company)).unwrap();
    }
    write!(
        out,
        "<h1>{title}</h1><p class=summary>{}</p><h2>{}</h2>",
        b.summary_localized(english),
        ui("Навыки вакансии", "Job skills")
    )
    .unwrap();
    if b.rows.is_empty() {
        out.push_str(ui(
            "<p>В разборе вакансии нет требований к навыкам.</p>",
            "<p>The vacancy has no skill requirements.</p>",
        ));
    }
    out.push_str("<ul class=requirements>");
    for row in &b.rows {
        let kind = if row.required {
            ui("Обязательно", "Required")
        } else {
            ui("Будет плюсом", "Preferred")
        };
        write!(
            out,
            "<li><div><small>{kind}</small><strong>{}</strong></div><div>{}",
            escape(&row.names.join(ui(" или ", " or "))),
            if english {
                match row.state() {
                    "Есть пример" => "Example available",
                    "Указано в профиле" => "Listed in profile",
                    _ => "No evidence recorded",
                }
            } else {
                row.state()
            }
        )
        .unwrap();
        for &i in &row.sources {
            let (kind, source) = b.examples[i];
            write!(
                out,
                "<a href=\"#example-{i}\" data-example-key=\"{}\">{}</a>",
                example_key(kind, source.id),
                escape(&source.title)
            )
            .unwrap();
        }
        out.push_str("</div></li>");
    }
    out.push_str(ui(
        "</ul><section id=\"interview-examples\"><h2>Что рассказать на интервью</h2>",
        "</ul><section id=\"interview-examples\"><h2>Examples for your interview</h2>",
    ));
    let relevant = b.relevant();
    if relevant.is_empty() {
        out.push_str(ui(
            "<p>Добавьте в профиль проект или кейс и свяжите его с навыком из вакансии.</p>",
            "<p>Add a case or project and link it to a skill required by the job.</p>",
        ));
    }
    for i in relevant {
        let (kind, s) = b.examples[i];
        let key = example_key(kind, s.id);
        let kind = if english {
            match kind {
                "Кейс" => "Case",
                "Проект" => "Project",
                _ => "Work experience",
            }
        } else {
            kind
        };
        write!(
            out,
            "<article id=\"example-{i}\" data-example-key=\"{key}\"><small>{kind} · #{}</small><h3>{}</h3>",
            s.id,
            escape(&s.title)
        )
        .unwrap();
        for (label, value) in details(s) {
            let label = if english {
                match label {
                    "Действие" => "Action",
                    "Решение" => "Solution",
                    "Результат" => "Result",
                    _ => "Description",
                }
            } else {
                label
            };
            write!(out, "<p><b>{label}</b> — {}</p>", escape(value)).unwrap();
        }
        out.push_str("</article>");
    }
    out.push_str("</section></main></body></html>\n");
    out
}

pub fn text(b: &Brief<'_>) -> String {
    let mut out = format!("{}\n", b.vacancy.title);
    if let Some(company) = &b.vacancy.company {
        writeln!(out, "{company}").unwrap();
    }
    writeln!(out, "{}\n", b.summary()).unwrap();
    for row in &b.rows {
        let kind = if row.required {
            "обязательно"
        } else {
            "будет плюсом"
        };
        write!(
            out,
            "• {} [{kind}] — {}",
            row.names.join(" или "),
            row.state()
        )
        .unwrap();
        for &i in &row.sources {
            let (kind, s) = b.examples[i];
            write!(out, " · {kind} #{} «{}»", s.id, s.title).unwrap();
        }
        out.push('\n');
    }
    for i in b.relevant() {
        let (kind, s) = b.examples[i];
        writeln!(out, "\n{kind} #{} · {}", s.id, s.title).unwrap();
        for (label, value) in details(s) {
            writeln!(out, "{label} — {value}").unwrap();
        }
    }
    out
}
