use std::{collections::BTreeSet, env, fs, path::Path};

// Only a complete, fixed application message can be repeated in the log. Build
// this allowlist from the existing translations, without shipping source files
// or trying to redact arbitrary service responses, paths or form values.
fn collect_messages(dir: &Path, messages: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_stem().is_some_and(|name| name == "tests") {
            continue;
        }
        if path.is_dir() {
            collect_messages(&path, messages);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let source = fs::read_to_string(&path).unwrap();
            for line in source
                .lines()
                .take_while(|line| !line.starts_with("mod tests {"))
            {
                // Deliberately accept only plain single-line literals. Anything
                // formatted or escaped falls back to a fixed error category.
                for text in line.split('"').skip(1).step_by(2) {
                    if (8..=1024).contains(&text.len())
                        && (text.contains(" / ") || text.ends_with('.'))
                        && text.chars().any(|c| matches!(c, 'А'..='я' | 'Ё' | 'ё'))
                        && !text.contains(['{', '}', '\\', '\t', '\n'])
                        && !text.contains("://")
                    {
                        messages.insert(text.to_owned());
                    }
                }
            }
        }
    }
}

fn main() {
    let mut messages = BTreeSet::new();
    collect_messages(Path::new("src"), &mut messages);
    let out = std::path::PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(
        out.join("diagnostic_messages.rs"),
        format!("&{:?}", messages.into_iter().collect::<Vec<_>>()),
    )
    .unwrap();
    println!("cargo:rerun-if-changed=src");
    tauri_build::build();
}
