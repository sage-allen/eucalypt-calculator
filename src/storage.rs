use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::calculator::{UserFunction, has_cycle, parse_function_def};

const FILE_HEADER: &str =
    "# Eucalypt saved functions\n# One definition per line, e.g. :def f(x) = x^2 + 1\n";

pub(crate) struct LoadOutcome {
    pub(crate) functions: BTreeMap<String, UserFunction>,
    pub(crate) warning: Option<String>,
}

pub(crate) fn functions_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("EUCALYPT_FUNCTIONS_FILE").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(path));
    }
    #[cfg(windows)]
    {
        if let Some(appdata) = env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(appdata).join("eucalypt").join("functions.euc"));
        }
        env::var_os("USERPROFILE")
            .filter(|v| !v.is_empty())
            .map(|home| PathBuf::from(home).join(".eucalypt").join("functions.euc"))
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(xdg).join("eucalypt").join("functions.euc"));
        }
        env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(|home| {
                PathBuf::from(home)
                    .join(".config")
                    .join("eucalypt")
                    .join("functions.euc")
            })
    }
}

pub(crate) fn load_functions(path: &Path) -> LoadOutcome {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return LoadOutcome {
                functions: BTreeMap::new(),
                warning: None,
            };
        }
        Err(err) => {
            return LoadOutcome {
                functions: BTreeMap::new(),
                warning: Some(format!("Could not read saved functions: {err}")),
            };
        }
    };

    let mut functions = BTreeMap::new();
    let mut warning = None;
    for (index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let body = strip_def_prefix(line);
        match parse_function_def(body) {
            Ok((name, func)) => {
                functions.insert(name, func);
            }
            Err(err) => {
                if warning.is_none() {
                    warning = Some(format!(
                        "Skipped saved function on line {}: {err}",
                        index + 1
                    ));
                }
            }
        }
    }

    let cyclic: Vec<String> = functions
        .keys()
        .filter(|name| has_cycle(name, &functions))
        .cloned()
        .collect();
    for name in cyclic {
        functions.remove(&name);
        if warning.is_none() {
            warning = Some(format!("Skipped recursive saved function '{name}'"));
        }
    }

    LoadOutcome { functions, warning }
}

pub(crate) fn save_functions(
    path: &Path,
    functions: &BTreeMap<String, UserFunction>,
) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut content = String::from(FILE_HEADER);
    for (name, func) in functions {
        content.push_str(&format!(":def {} = {}\n", func.signature(name), func.source));
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("functions.euc");
    let temp_path = path.with_file_name(format!("{file_name}.{}.tmp", std::process::id()));
    fs::write(&temp_path, content)?;
    if let Err(err) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(err);
    }
    Ok(())
}

fn strip_def_prefix(line: &str) -> &str {
    if let Some(rest) = line.strip_prefix(':') {
        let rest = rest.trim_start();
        if rest.len() >= 3
            && rest[..3].eq_ignore_ascii_case("def")
            && rest[3..].starts_with(char::is_whitespace)
        {
            return rest[3..].trim_start();
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calculator::{Calculator, Outcome};
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn unique_temp_file(name: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        env::temp_dir()
            .join(format!("eucalypt-test-{}-{id}", std::process::id()))
            .join(name)
    }

    #[test]
    fn round_trips_functions_including_forward_references() {
        let path = unique_temp_file("functions.euc");
        let mut calc = Calculator::default();
        calc.submit(":def b(x) = x^2").unwrap();
        calc.submit(":def a(x) = b(x) + 1").unwrap();
        calc.submit(":def hyp(u, v) = sqrt(u^2 + v^2)").unwrap();

        save_functions(&path, calc.functions()).unwrap();

        // Reload into a brand-new calculator session (`a` appears before `b` in the sorted file).
        let loaded = load_functions(&path);
        assert!(loaded.warning.is_none(), "{:?}", loaded.warning);
        let reloaded = Calculator::with_functions(loaded.functions);
        assert_eq!(reloaded.preview("a(4)"), Ok(Outcome::Value(17.0)));
        assert_eq!(reloaded.preview("hyp(3, 4)"), Ok(Outcome::Value(5.0)));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn missing_file_loads_empty_and_invalid_or_cyclic_lines_are_skipped() {
        let missing = unique_temp_file("does-not-exist.euc");
        let loaded = load_functions(&missing);
        assert!(loaded.functions.is_empty());
        assert!(loaded.warning.is_none());

        let path = unique_temp_file("mixed.euc");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "# comment\n\
             :def ok(x) = x * 2\n\
             bare(x) = ok(x) + 1\n\
             :def broken(x) = ???\n\
             :def loop_a(x) = loop_b(x)\n\
             :def loop_b(x) = loop_a(x)\n",
        )
        .unwrap();

        let loaded = load_functions(&path);
        assert!(loaded.warning.is_some());
        assert!(loaded.functions.contains_key("ok"));
        assert!(loaded.functions.contains_key("bare"));
        assert!(!loaded.functions.contains_key("broken"));
        assert!(!loaded.functions.contains_key("loop_a"));
        assert!(!loaded.functions.contains_key("loop_b"));

        let calc = Calculator::with_functions(loaded.functions);
        assert_eq!(calc.preview("bare(5)"), Ok(Outcome::Value(11.0)));

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
