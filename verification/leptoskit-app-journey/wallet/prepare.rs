//! Adds wallet source to a real public-generator workspace, retaining its hosts.
#[path = "framework.rs"]
mod framework;
#[path = "members.rs"]
mod members;
#[path = "native_config.rs"]
mod native_config;
use std::{
    error::Error,
    fs,
    ops::Range,
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

/// Gather and validate every expected generated member before changing files.
/// A new public template must fail visibly rather than receiving partial hooks.
pub(crate) fn run(project: &Path) -> Result<()> {
    prepare(project, NativeRuntime::Wallet)
}

/// Selects one composed Rust service for local-wallet RPC verification.
pub(crate) fn run_rpc(project: &Path) -> Result<()> {
    prepare(project, NativeRuntime::Journey)
}

#[derive(Clone, Copy)]
enum NativeRuntime {
    Wallet,
    Journey,
}

impl NativeRuntime {
    fn plugin(self) -> &'static str {
        match self {
            Self::Wallet => "solana-wallet",
            Self::Journey => "solana-journey",
        }
    }

    fn dependency(self, sdk: &Path) -> String {
        match self {
            Self::Wallet => {
                "solana_kit_leptoskit = { version = \"=0.5.2\", features = [\"wallet-host\"] }\n"
                    .into()
            }
            Self::Journey => format!(
                "solana_kit_app_journey_runtime = {{ path = {:?} }}\n",
                sdk.join("verification/leptoskit-app-journey/runtime")
            ),
        }
    }
}

fn prepare(project: &Path, runtime: NativeRuntime) -> Result<()> {
    let sdk = fs::canonicalize(".")?;
    framework::verify_generated(&fs::read_to_string(
        sdk.join("verification/leptoskit-app-journey/runtime/Cargo.toml"),
    )?)?;
    let project = fs::canonicalize(project)?;
    let edits = plan(&sdk, &project, runtime)?;
    write(&project, edits)
}

/// Hold every edit until the generated guest, hosts and dependency shapes agree.
/// A changed template must fail before any member receives a partial adaptation.
fn plan(sdk: &Path, project: &Path, runtime: NativeRuntime) -> Result<Vec<(PathBuf, String)>> {
    let members = members::detect(project)?;
    let mut edits = guest(sdk, &project.join(members.app))?;

    for (platform, gate) in [
        ("macos", "target_os = \"macos\""),
        ("android", "target_os = \"android\""),
        ("ios", "target_os = \"ios\""),
        ("windows", "target_os = \"windows\""),
        ("linux", "target_os = \"linux\""),
        ("tui", "not(target_arch = \"wasm32\")"),
    ] {
        let path = project.join(platform).join("Cargo.toml");
        let contents = fs::read_to_string(&path)?;
        let dependency = runtime.dependency(sdk);
        let section = format!("target.'cfg({gate})'.dependencies");
        edits.push((path, dependency_entry(&contents, &dependency, &section)?));
    }

    let config = project.join("leptoskit.toml");
    let contents = fs::read_to_string(&config)?;
    edits.push((config, native_config::select(&contents, runtime.plugin())?));

    for member in [
        Path::new("."),
        members.backend.as_path(),
        members.shared.as_path(),
    ] {
        let path = project.join(member).join("Cargo.toml");
        edits.push((path.clone(), fs::read_to_string(path)?));
    }

    for (path, contents) in &edits {
        if path.file_name().is_some_and(|name| name == "Cargo.toml") {
            framework::verify_generated(contents)?;
        }
    }

    Ok(edits)
}

fn write(project: &Path, edits: Vec<(PathBuf, String)>) -> Result<()> {
    for (path, _) in &edits {
        destination(project, path)?;
    }

    for (path, contents) in edits {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        fs::write(path, contents)?;
    }

    Ok(())
}

fn destination(project: &Path, path: &Path) -> Result<()> {
    if !path.starts_with(project) {
        return Err("fixture destination escaped generated project".into());
    }

    for member in path.ancestors().take_while(|member| *member != project) {
        regular_destination(member, path)?;
    }

    Ok(())
}

/// Missing entries are new generated modules. Existing parents must remain
/// directories and existing destinations must remain regular files, never links.
fn regular_destination(member: &Path, destination: &Path) -> Result<()> {
    let metadata = match fs::symlink_metadata(member) {
        Ok(metadata) => metadata,

        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let regular = if member == destination {
        metadata.is_file()
    } else {
        metadata.is_dir()
    };

    if metadata.file_type().is_symlink() || !regular {
        return Err("fixture destination must not redirect through a symlink".into());
    }

    Ok(())
}

/// Keep the generated ABI exports and native shells; replace only their app
/// callbacks and install the ordinary source modules they invoke.
fn guest(sdk: &Path, app: &Path) -> Result<Vec<(PathBuf, String)>> {
    let entry = app.join("src/lib.rs");
    let original = fs::read_to_string(&entry)?;

    if !original.contains("pub extern \"C\" fn leptoskit_main()") {
        return Err("expected a real public-generator native app entry".into());
    }

    let mut source = guest_entry(&original)?;

    if !source.contains("mod wallet_fixture;") {
        source.push_str(
            "\n#[cfg(all(target_arch = \"wasm32\", feature = \"native\"))]\nmod wallet_fixture;\n",
        );
    }

    let mut edits = vec![(entry, source)];
    let templates = sdk.join("verification/leptoskit-app-journey/wallet");

    for (template, destination) in [
        ("guest/mod.rs", "mod.rs"),
        ("guest/trace.rs", "trace.rs"),
        ("guest/flow.rs", "flow.rs"),
        ("guest/flow/local.rs", "flow/local.rs"),
        ("guest/flow/mobile.rs", "flow/mobile.rs"),
        ("guest/flow/approval.rs", "flow/approval.rs"),
        ("guest/flow/rpc.rs", "flow/rpc.rs"),
        ("guest/flow/rpc/panel.rs", "flow/rpc/panel.rs"),
        ("guest/flow/rpc/transfer.rs", "flow/rpc/transfer.rs"),
        ("guest/flow/rpc/submission.rs", "flow/rpc/submission.rs"),
        ("guest/flow/rpc/error.rs", "flow/rpc/error.rs"),
        ("guest/flow/rpc/subscription.rs", "flow/rpc/subscription.rs"),
        (
            "guest/flow/rpc/subscription/activity.rs",
            "flow/rpc/subscription/activity.rs",
        ),
        (
            "guest/flow/rpc/subscription/delivery.rs",
            "flow/rpc/subscription/delivery.rs",
        ),
        (
            "guest/flow/rpc/subscription/panel.rs",
            "flow/rpc/subscription/panel.rs",
        ),
        (
            "guest/flow/rpc/subscription/transport.rs",
            "flow/rpc/subscription/transport.rs",
        ),
    ] {
        edits.push((
            app.join("src/wallet_fixture").join(destination),
            fs::read_to_string(templates.join(template))?,
        ));
    }

    let manifest = app.join("Cargo.toml");
    let mut contents = fs::read_to_string(&manifest)?;

    for dependency in guest_dependencies() {
        contents = dependency_entry(&contents, dependency, "dependencies")?;
    }

    contents = framework_pins(contents)?;
    edits.push((manifest, contents));
    Ok(edits)
}

/// Pin every framework crate the generated template reaches transitively to
/// the reviewed release. `cfg(any())` contributes the version requirements to
/// Cargo's resolver without compiling these crates on any target.
fn framework_pins(contents: String) -> Result<String> {
    let section = "target.'cfg(any())'.dependencies";
    let marker = format!("[{section}]\n");
    let entries: Vec<String> = framework::TRANSITIVE_PINS
        .iter()
        .map(|package| format!("{package} = {{ version = {:?} }}", framework::VERSION))
        .collect();

    if contents.contains(&marker) {
        let mut contents = contents;

        for entry in &entries {
            contents = dependency_entry(&contents, &format!("{entry}\n"), section)?;
        }

        return Ok(contents);
    }

    let mut contents = contents;

    if !contents.ends_with('\n') {
        contents.push('\n');
    }

    contents.push('\n');
    contents.push_str(&marker);

    for entry in entries {
        contents.push_str(&entry);
        contents.push('\n');
    }

    Ok(contents)
}

fn guest_entry(original: &str) -> Result<String> {
    let original_main = concat!(
        "let state = Counter::default();\n",
        "\tlet navigation = routes::Navigation::new(routes::Route::Home);\n",
        "\tnavigation.bind_system_back();\n",
        "\t#[cfg(feature = \"devtools\")]\n",
        "\tleptoskit::devtools::track_router(&navigation);\n",
        "\tleptoskit::guest::mount(move || {\n",
        "\t\tleptoskit::reactive::provide_context(state.clone());\n",
        "\t\tnavigation.render()\n",
        "\t});",
    );
    let original_event = "leptoskit::guest::dispatch(node, kind, ptr, len)\n}";
    let previous_event = "let result = leptoskit::guest::dispatch(node, kind, ptr, len);\n\twallet_fixture::poll();\n\tresult\n}";
    let current_event = "let result = leptoskit::guest::dispatch(node, kind, ptr, len);\n\twallet_fixture::event(node, kind, result);\n\twallet_fixture::poll();\n\tresult\n}";
    // The generated `leptoskit_poll` export drives the runtime's own executor;
    // the fixture's executor runs after it on the same host wake.
    let original_poll = "leptoskit::guest::poll();\n}";
    let current_poll = "leptoskit::guest::poll();\n\twallet_fixture::poll();\n}";
    let source = original.replace(original_main, "wallet_fixture::main();");
    let source = source.replace(original_event, current_event);
    let source = source.replace(previous_event, current_event);
    let source = source.replace(original_poll, current_poll);

    if source.matches("wallet_fixture::main();").count() != 1
        || source.matches(current_event).count() != 1
        || source.matches(current_poll).count() != 1
    {
        return Err("generated entry contract changed; inspect the new public template".into());
    }

    Ok(source)
}

fn guest_dependencies() -> [&'static str; 9] {
    [
        "solana_kit_leptoskit = { version = \"=0.5.2\", features = [\"wallet-session\", \"wallet-ui\"] }\n",
        "solana_kit_core = { version = \"=0.2.3\", features = [\"crypto\"] }\n",
        "solana_kit_wallet = { version = \"=0.3.3\", features = [\"mwa\"] }\n",
        "solana_kit_client = { version = \"=0.2.3\", default-features = false, features = [\"confirmation-factories\"] }\n",
        "solana_kit_system = { version = \"=0.2.3\" }\n",
        "leptoskit_bridge = { version = \"=0.5.2\", features = [\"guest\"] }\n",
        "futures = { version = \"=0.3.34\", default-features = false, features = [\"executor\", \"std\"] }\n",
        "base64 = \"=0.22.1\"\n",
        "serde_json = \"=1.0.157\"\n",
    ]
}

fn dependency_entry(contents: &str, dependency: &str, section: &str) -> Result<String> {
    let name = dependency
        .split_once('=')
        .ok_or("dependency needs a name")?
        .0
        .trim();
    let current = dependency.trim_end();
    let range = section_range(contents, section);

    if range
        .as_ref()
        .is_some_and(|range| contents[range.clone()].lines().any(|line| line == current))
    {
        return Ok(contents.to_owned());
    }

    if name == "serde_json"
        && let Some(range) = range.clone()
        && let Some(updated) =
            replace_in_section(contents, range, "serde_json = \"=1.0.154\"", current)
    {
        return Ok(updated);
    }

    if contents.lines().any(|line| {
        line.split_once('=')
            .is_some_and(|(key, _)| key.trim() == name)
    }) {
        return Err("existing dependency must be reviewed before fixture adaptation".into());
    }

    let marker = format!("[{section}]\n");

    if contents.matches(&marker).count() != 1 {
        return Err("expected one generated dependency section".into());
    }

    Ok(contents.replacen(&marker, &format!("{marker}{dependency}"), 1))
}

fn section_range(contents: &str, section: &str) -> Option<Range<usize>> {
    let marker = format!("[{section}]\n");

    if contents.matches(&marker).count() != 1 {
        return None;
    }

    let start = contents.find(&marker)? + marker.len();
    let end = contents[start..]
        .find("\n[")
        .map_or(contents.len(), |offset| start + offset);

    Some(start..end)
}

/// Replaces `previous` only when it is the whole line inside the section range.
fn replace_in_section(
    contents: &str,
    range: Range<usize>,
    previous: &str,
    replacement: &str,
) -> Option<String> {
    let body = &contents[range.clone()];
    let mut search = 0;

    loop {
        let offset = search + body[search..].find(previous)?;
        let before = &body[..offset];
        let after = &body[offset + previous.len()..];

        if (offset == 0 || before.ends_with('\n')) && (after.is_empty() || after.starts_with('\n'))
        {
            return Some(format!(
                "{}{}{}{}{}",
                &contents[..range.start],
                before,
                replacement,
                after,
                &contents[range.end..]
            ));
        }

        search = offset + previous.len();
    }
}

#[cfg(test)]
#[path = "prepare_tests.rs"]
mod tests;
