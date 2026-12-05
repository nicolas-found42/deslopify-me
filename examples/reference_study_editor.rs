//! Local adapter for running the same study settings against either editor revision.

#[cfg(feature = "parity-fixtures")]
use chrono::Utc;
#[cfg(feature = "parity-fixtures")]
use deslopify_me::{
    api::{LocalServer, StartRun},
    providers, runner,
};
#[cfg(feature = "parity-fixtures")]
use serde_json::{Value, json};
#[cfg(feature = "parity-fixtures")]
use sha2::{Digest, Sha256};
use std::{env, path::Path};
#[cfg(feature = "parity-fixtures")]
use std::{fs, time::Instant};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--help"] {
        println!("reference_study_editor --run SETTINGS.json SOURCE.txt RUN_DIR");
        return;
    }
    let [action, settings, input, out] = args.as_slice() else {
        eprintln!("reference_study_editor --help");
        std::process::exit(2);
    };
    if action != "--run" {
        eprintln!("The editor requires explicit --run.");
        std::process::exit(2);
    }
    if let Err(error) = run(Path::new(settings), Path::new(input), Path::new(out)) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(feature = "parity-fixtures")]
fn run(config: &Path, input: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let study: Value = serde_json::from_slice(&fs::read(config)?)?;
    let source = fs::read_to_string(input)?;
    let one_writer = study["writer_spec"]
        .as_str()
        .filter(|name| {
            (name.starts_with("openrouter:") || name.starts_with("ollama:")) && !name.contains(',')
        })
        .ok_or("Freeze one explicit OpenRouter or Ollama Cloud writer for both editor arms.")?;
    let model = study["editor_judge"]
        .as_str()
        .ok_or("Missing editor judge.")?;
    let temperature = study["temperature"]
        .as_f64()
        .ok_or("Missing temperature.")?;
    let budget = study["editor_budget_usd"]
        .as_f64()
        .filter(|value| *value > 0.)
        .ok_or("Freeze a positive editor budget.")?;
    let max_iters = study["max_rounds"]
        .as_u64()
        .filter(|value| *value > 0)
        .ok_or("Freeze a positive round limit.")?;
    let profile = study["profile"]
        .as_str()
        .filter(|value| matches!(*value, "general" | "academic"))
        .ok_or("Freeze a valid profile.")?;
    let policy = study["policy_path"]
        .as_str()
        .ok_or("Freeze the policy path.")?;
    let mut settings = runner::load_settings();
    let writers = providers::resolve_members(&[one_writer.to_owned()], &Default::default());
    if writers.len() != 1 {
        return Err("The explicit writer did not resolve.".into());
    }
    if study["max_tokens"].as_u64() != Some(providers::writer_spec(&writers[0]).max_tokens) {
        return Err("Writer token caps must match the native writer.".into());
    }
    settings["team"] = json!(writers);
    settings["escalate"] = Value::Null;
    settings["profile"] = json!(profile);
    settings["judge"] = json!(model);
    settings["battery"] = json!(policy);
    settings["temp"] = json!(format!("{temperature},{temperature}"));
    if let Some(terms) = study["allowed_terms"].as_array() {
        let terms = terms
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()
            .ok_or("Allowed terms must be strings.")?;
        settings["allow"] = json!(terms.join(","));
    }
    settings["budget"] = json!(budget);
    settings["k"] = json!(1);
    settings["max_iters"] = json!(max_iters);
    settings["endless"] = json!(false);

    // This optional probe captures exact delivered writer messages outside both engines.
    // Require it up front so an uninstrumented run does not consume study budget.
    if !cfg!(feature = "parity-fixtures") || env::var_os("DESLOP_TEST_OPENROUTER_BASE").is_none() {
        return Err(
            "Use the parity-fixtures build with the study's capped loopback recorder.".into(),
        );
    }
    if one_writer.starts_with("ollama:")
        && env::var_os("DESLOP_TEST_OLLAMA_BASE") != env::var_os("DESLOP_TEST_OPENROUTER_BASE")
    {
        return Err("Both editor transports must use the same study recorder.".into());
    }
    let policy_sha256 = format!("{:x}", Sha256::digest(fs::read(policy)?));
    let binary_sha256 = format!("{:x}", Sha256::digest(fs::read(env::current_exe()?)?));
    let started_at = Utc::now().to_rfc3339();
    let started = Instant::now();
    let service = LocalServer::for_study(settings, out.to_path_buf())?;
    let client = service.client();
    let created = client.start(&StartRun {
        text: source.clone(),
        team: None,
        backup: None,
    })?;
    let snapshot = loop {
        let status = client.status(&created.id)?;
        if !status.running {
            break status.snapshot;
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    };
    let finished = client.result(&created.id)?;
    let error = finished.error;
    let output_path = out.join("best.txt");
    let output_sha256 = output_path
        .is_file()
        .then(|| fs::read(output_path).map(|data| format!("{:x}", Sha256::digest(data))))
        .transpose()?;
    let receipt = json!({
        "observation": study["observation"],
        "started_at": started_at,
        "ended_at": Utc::now().to_rfc3339(),
        "binary_sha256": binary_sha256,
        "policy_sha256": policy_sha256,
        "source_sha256": format!("{:x}", Sha256::digest(source.as_bytes())),
        "output_sha256": output_sha256,
        "writer_calls": snapshot.calls_gen,
        "settings": {
            "writer_spec": one_writer, "max_tokens": study["max_tokens"], "profile": profile,
            "editor_judge": model, "temperature": temperature, "max_rounds": max_iters,
            "editor_budget_usd": budget, "allowed_terms": study["allowed_terms"].as_array()
                .cloned().unwrap_or_default(),
        },
        "seconds": started.elapsed().as_secs_f64(),
        "cost_usd": snapshot.cost_jev + snapshot.cost_gen,
        "terminal_status": snapshot.status,
        "accepted": snapshot.success,
        "error": error,
    });
    fs::write(
        out.join("reference-study-terminal.json"),
        serde_json::to_vec_pretty(&receipt)?,
    )?;
    if let Some(error) = error {
        return Err(error.into());
    }
    Ok(())
}

#[cfg(not(feature = "parity-fixtures"))]
fn run(_: &Path, _: &Path, _: &Path) -> Result<(), Box<dyn std::error::Error>> {
    Err("Use the parity-fixtures build with the study's capped loopback recorder.".into())
}
