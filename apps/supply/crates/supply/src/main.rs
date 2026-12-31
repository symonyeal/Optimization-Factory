// Native entry point. R: source root; N: physical network; c: scenario configuration.
mod cuts;
mod risk;
mod server;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

const HELP: &str = "Supply Chain Cuts — native Rust pipeline

  supply build [--root .] [--out site]        Verify sources; rebuild explorer JS and CSV
  supply serve [--root .] [--listen 127.0.0.1:8000]
  supply verify [--root .]                    Verify every committed input hash
  supply context [--root .] [--out site]       Build observational context from raw sources
  supply network [--root .] [--sector liion|pv|joint] [--config FILE] [--out FILE]
  supply evaluate [--network FILE] [--config FILE] --states FILE [--out FILE]
  supply cuts [--network FILE] [--config FILE] [--out FILE]
  supply risk [--network FILE] [--config FILE] --law FILE --cuts FILE [--out FILE]
  supply run [--config FILE] --law FILE --out DIRECTORY

Config JSON controls source options (sector,ncm,cutoff,basis,exclusions), recourse
(choice,shares,T,h,sigma,L,durations), search (alpha,k,time_limit) and sampling
(n,seed). Defaults retain reference behaviour. Search/sampling time limit:60s.
Risk uses an explicitly supplied frozen onset law; it does not silently refit rates.
An incomplete cut search cannot be used to certify a risk upper bound.
";

fn read(path: &Path) -> Result<Value, String> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| e.to_string())
}
fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    // Write beside the target, then rename, so a failed write never leaves a partial file.
    let mut candidate = path.as_os_str().to_owned();
    candidate.push(".candidate");
    fs::write(&candidate, bytes).map_err(|e| e.to_string())?;
    fs::rename(&candidate, path).map_err(|e| e.to_string())
}
fn emit(value: &Value, out: Option<&String>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    if let Some(path) = out {
        write(Path::new(path), text.as_bytes())
    } else {
        print!("{text}");
        Ok(())
    }
}
fn write_context(root: &Path, out: &Path) -> Result<Value, String> {
    let c = sc_data::context(root)?;
    write(
        &out.join("context.js"),
        format!("window.CONTEXT={c};\n").as_bytes(),
    )?;
    write(
        &out.join("context.csv"),
        sc_data::context_csv(&c)?.as_bytes(),
    )?;
    Ok(
        json!({"production":c["production"].as_array().unwrap().len(),
        "refining":c["refining"].as_array().unwrap().len()}),
    )
}
fn network(root: &Path, opts: &BTreeMap<String, String>, config: &Value) -> Result<Value, String> {
    let mut n = if let Some(path) = opts.get("network") {
        read(Path::new(path))?
    } else {
        sc_data::network(root, config)?
    };
    if config["choice"].as_bool().unwrap_or(false) {
        n["recipe_bom"] = json!([sc_data::bill(root, 0.0)?, sc_data::bill(root, 1.0)?]);
    }
    Ok(n)
}
type Options = BTreeMap<String, String>;

/// `--option value` pairs; an unknown, repeated or valueless option is an error.
fn options(args: &[String]) -> Result<Options, String> {
    let mut opts = BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let key = args[i]
            .strip_prefix("--")
            .ok_or("Expected --option value")?;
        if ![
            "root", "out", "network", "config", "sector", "states", "law", "cuts", "listen",
        ]
        .contains(&key)
        {
            return Err(format!("Unknown option: --{key}"));
        }
        let value = args.get(i + 1).ok_or("Option needs a value")?;
        if opts.insert(key.to_string(), value.clone()).is_some() {
            return Err(format!("Repeated option: {key}"));
        }
        i += 2;
    }
    Ok(opts)
}

/// The scenario: --config FILE (default {}) with --sector applied, then validated.
fn scenario(opts: &Options) -> Result<Value, String> {
    let mut config = if let Some(path) = opts.get("config") {
        read(Path::new(path))?
    } else {
        json!({})
    };
    if !config.is_object() {
        return Err("Config must be a JSON object".into());
    }
    if let Some(sector) = opts.get("sector") {
        config["sector"] = json!(sector);
    }
    sc_data::config::validate(&config)?;
    Ok(config)
}

fn site(root: &Path, opts: &Options) -> PathBuf {
    opts.get("out")
        .map(PathBuf::from)
        .unwrap_or(root.join("site"))
}

/// Verify sources, then publish the explorer payload and context as one generation.
fn build(root: &Path, opts: &Options) -> Result<(), String> {
    let checked = sc_data::verify(root)?;
    let generation = publication::Generation::new(&site(root, opts), "site")?;
    let c = write_context(root, generation.root())?;
    let runs: Vec<String> = serde_json::from_value(sc_site::release(root)?["runs"].clone())
        .map_err(|e| e.to_string())?;
    let data = sc_site::plain(sc_site::build(root, &runs)?);
    let saved: usize = [
        &data,
        &data["choice"],
        &data["pv"],
        &data["joint"],
        &data["joint_choice"],
    ]
    .iter()
    .filter_map(|block| block["configs"].as_object().map(|x| x.len()))
    .sum();
    write(
        &generation.root().join("data.js"),
        format!("window.DATA = {data};\n").as_bytes(),
    )?;
    generation.project()?;
    emit(
        &json!({"sources":checked["count"],"context":c,"builder":"native Rust",
        "saved_configurations":saved}),
        None,
    )
}

/// Run provenance: digests of the outputs in `out`, this binary, the source lock, the law
/// bytes and the network, with the configuration, solver and committed source count.
fn manifest(
    root: &Path,
    out: &Path,
    law_bytes: &[u8],
    n: &Value,
    config: &Value,
    checked: &Value,
) -> Result<Value, String> {
    let executable =
        fs::read(std::env::current_exe().map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let hashes: [(&str, String); 3] = ["network.json", "cuts.json", "risk.json"]
        .map(|name| (name, sc_data::digest(&fs::read(out.join(name)).unwrap())));
    Ok(
        json!({"engine":"native Rust","version":env!("CARGO_PKG_VERSION"),
        "output_sha256":hashes.into_iter().collect::<BTreeMap<_,_>>(),
        "binary_sha256":sc_data::digest(&executable),"source_lock_sha256":sc_data::digest(
            &fs::read(root.join("SOURCES.lock")).map_err(|e|e.to_string())?),
        "law_sha256":sc_data::digest(law_bytes),"network_sha256":sc_data::digest(
            serde_json::to_string(n).map_err(|e|e.to_string())?.as_bytes()),
        "config":config,"solver":sc_model::version(),"committed_sources":checked["count"]}),
    )
}

/// Network, cut certificate, risk and a manifest of their digests in a new directory.
fn run(root: &Path, opts: &Options, config: &Value) -> Result<(), String> {
    let out = PathBuf::from(opts.get("out").ok_or("--out DIRECTORY required")?);
    let generation = publication::Generation::new(&out, "run")?;
    generation.require_new()?;
    let out = generation.root();
    let law_path = Path::new(opts.get("law").ok_or("--law FILE required")?);
    let law_bytes = fs::read(law_path).map_err(|e| e.to_string())?;
    let law: Value = serde_json::from_slice(&law_bytes).map_err(|e| e.to_string())?;
    let checked = sc_data::verify(root)?;
    let n = network(root, opts, config)?;
    let search = cuts::search(&n, config)?;
    let cut = search.report();
    let save = |value: &Value, name: &str| {
        emit(value, Some(&out.join(name).to_string_lossy().into_owned()))
    };
    save(&n, "network.json")?;
    save(cut, "cuts.json")?;
    let result = if let cuts::Outcome::Complete(accepted) = &search {
        risk::run(&n, config, &law, accepted)?
    } else {
        json!({"status":"incomplete_cuts","complete":false})
    };
    save(&result, "risk.json")?;
    let mut stamp = manifest(root, out, &law_bytes, &n, config, &checked)?;
    stamp["status"] = result["status"].clone();
    stamp["cuts_complete"] = cut["complete"].clone();
    save(&stamp, "manifest.json")?;
    generation.accept_new()?;
    emit(&stamp, None)
}

/// `context`: rebuild the observational context as one published generation.
fn context(root: &Path, opts: &Options) -> Result<(), String> {
    let generation = publication::Generation::new(&site(root, opts), "context")?;
    let result = write_context(root, generation.root())?;
    generation.project()?;
    emit(&result, None)
}

/// `evaluate`: recourse certificates for the dense outage states in --states FILE.
fn evaluate(root: &Path, opts: &Options, config: &Value) -> Result<(), String> {
    let states = read(Path::new(
        opts.get("states").ok_or("--states FILE required")?,
    ))?;
    let states: Vec<Vec<f64>> = serde_json::from_value(states).map_err(|e| e.to_string())?;
    let n = network(root, opts, config)?;
    emit(&sc_model::evaluate(&n, config, &states)?, opts.get("out"))
}

/// `risk`: bracket and residual estimate for an admitted cut family under a frozen law.
fn assess(root: &Path, opts: &Options, config: &Value) -> Result<(), String> {
    let law = read(Path::new(opts.get("law").ok_or("--law FILE required")?))?;
    let cuts = read(Path::new(opts.get("cuts").ok_or("--cuts FILE required")?))?;
    let n = network(root, opts, config)?;
    let accepted = cuts::admit(&n, config, &cuts)?;
    emit(&risk::run(&n, config, &law, &accepted)?, opts.get("out"))
}

fn dispatch(command: &str, root: &Path, opts: &Options, config: &Value) -> Result<(), String> {
    let out = opts.get("out");
    match command {
        "verify" => emit(&sc_data::verify(root)?, out),
        "context" => context(root, opts),
        "build" => build(root, opts),
        "serve" => server::serve(
            &root.join("site"),
            opts.get("listen")
                .map(String::as_str)
                .unwrap_or("127.0.0.1:8000"),
        ),
        "network" => emit(&network(root, opts, config)?, out),
        "evaluate" => evaluate(root, opts, config),
        "cuts" => emit(
            cuts::search(&network(root, opts, config)?, config)?.report(),
            out,
        ),
        "risk" => assess(root, opts, config),
        "run" => run(root, opts, config),
        _ => Err(format!("Unknown command: {command}\n{HELP}")),
    }
}

fn execute() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|x| x == "--help" || x == "-h") {
        print!("{HELP}");
        return Ok(());
    }
    let opts = options(&args[1..])?;
    let root = PathBuf::from(opts.get("root").map(String::as_str).unwrap_or("."));
    let config = scenario(&opts)?;
    dispatch(&args[0], &root, &opts, &config)
}
fn main() {
    if let Err(error) = execute() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
