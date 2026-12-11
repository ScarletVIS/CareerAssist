use careerassist::{brief, model, render};

use serde::de::DeserializeOwned;
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

const HELP: &str = "CareerAssist — подготовка к вакансии по своему опыту
  careerassist demo [новый-отчёт.html]
  careerassist report опыт.json вакансия.json [новый-отчёт.html]

Без выходного файла отчёт выводится в терминал.";

fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let bytes = fs::read(path).map_err(|e| format!("{} — {e}", path.display()))?;
    model::parse(&bytes).map_err(|e| format!("{} — {e}", path.display()))
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let (profile, vacancy, output) = match args.as_slice() {
        [] => {
            println!("{HELP}");
            return Ok(());
        }
        [flag] if flag == "-h" || flag == "--help" => {
            println!("{HELP}");
            return Ok(());
        }
        [cmd, tail @ ..] if cmd == "demo" && tail.len() <= 1 => (
            model::parse(include_bytes!("../examples/experience.json"))
                .map_err(|e| e.to_string())?,
            model::parse(include_bytes!("../examples/vacancy.json")).map_err(|e| e.to_string())?,
            tail.first(),
        ),
        [cmd, profile, vacancy, tail @ ..] if cmd == "report" && tail.len() <= 1 => (
            read(profile.as_ref())?,
            read(vacancy.as_ref())?,
            tail.first(),
        ),
        _ => return Err(HELP.into()),
    };
    let brief = brief::build(&profile, &vacancy)?;
    if let Some(path) = output {
        let path = Path::new(path);
        let report = render::html(&brief);
        let mut file =
            fs::File::create_new(path).map_err(|e| format!("{} — {e}", path.display()))?;
        file.write_all(report.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("{} — {e}", path.display()))?;
        println!("Отчёт сохранён в {}", path.display());
    } else {
        let result = io::stdout()
            .lock()
            .write_all(render::text(&brief).as_bytes());
        if let Err(e) = result
            && e.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(e.to_string());
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
