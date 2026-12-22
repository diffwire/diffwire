use std::{fs, path::Path};

const RUNTIME: &str = "/* Tauri Specta runtime */";

// rc.30 erases generic payloads in its event and error helpers. Require the
// exact template we reviewed so an upgrade cannot silently weaken the bindings.
const PATCHES: [(&str, &str); 3] = [
    ("error: e as any", "error: e as E"),
    ("payload: any", "payload: TListen"),
    ("__TAURI_EVENT.Event<any>", "__TAURI_EVENT.Event<TListen>"),
];

fn typed_runtime(generated: &str) -> Result<String, String> {
    let (declarations, runtime) = generated
        .split_once(RUNTIME)
        .ok_or("Missing Tauri Specta runtime marker. Review the bindings generator.")?;
    let mut runtime = runtime.to_owned();
    for (pattern, replacement) in PATCHES {
        let occurrences = runtime.matches(pattern).count();
        if occurrences != 1 {
            return Err(format!(
                "Expected one occurrence of '{pattern}' in the Tauri Specta runtime, found {occurrences}. Review the bindings generator."
            ));
        }
        runtime = runtime.replace(pattern, replacement);
    }
    if runtime
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_' && ch != '$')
        .any(|word| word == "any")
    {
        return Err(
            "Unexpected 'any' in generated Tauri Specta helpers. Review the bindings generator."
                .into(),
        );
    }
    Ok(format!("{declarations}{RUNTIME}{runtime}"))
}

pub fn generate() -> Result<(), Box<dyn std::error::Error>> {
    // Validate before replacing the checked-in file.
    let staging = Path::new(env!("OUT_DIR")).join("bindings.ts");
    super::commands::bindings().export(specta_typescript::Typescript::default(), &staging)?;
    let bindings = typed_runtime(&fs::read_to_string(staging)?)?;
    fs::write(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../ui/src/lib/bindings.ts"),
        bindings,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str =
        "/* Tauri Specta runtime */ error: e as any; payload: any; __TAURI_EVENT.Event<any>";

    #[test]
    fn rejects_changed_templates() {
        for (pattern, _) in PATCHES {
            let error = typed_runtime(&SAMPLE.replace(pattern, "")).unwrap_err();
            assert!(error.contains(pattern));
        }
    }

    #[test]
    fn rejects_unexpected_erased_types() {
        assert!(typed_runtime(SAMPLE).is_ok());
        let error = typed_runtime(&format!("{SAMPLE}; type Other = Array<any>")).unwrap_err();
        assert!(error.contains("'any'"));
    }
}
