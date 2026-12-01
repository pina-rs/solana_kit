//! Select a desktop bundle or an already-installed app on an explicit simulator.
use crate::{Error, Result, android, require, rpc, validator::Validator};
use leptoskit_testing::native::{Application, NativeTester, Options, Platform};
use serde_json::json;
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
};

const DRIVER_STARTUP_SECONDS: u64 = 900;
const UI_WAIT_SECONDS: u64 = 30;
/// The prebuilt runner install and the `createSession` app launch share one
/// budget: cold CI installs took 45s, app launches took 55-100s, and one read
/// blocked for 77.5s against the driver's 30 second command default.
const IOS_LAUNCH_SECONDS: u64 = 180;
/// `wdaLaunchTimeout` is a millisecond capability.
const WDA_LAUNCH_MS: u64 = IOS_LAUNCH_SECONDS * 1_000;
const APP_NOT_RUNNING: u64 = 1;
const USAGE: &str = "usage: installed_wallet <macos|ios|android|android-mwa> <loopback-driver> <application> <fresh-config-directory> <fresh-run-directory> <validator-binary> [<device> <prebuilt-wda-directory|adb-binary> [<wallet-package>]]";

enum Target {
    Macos(String),
    Ios {
        identifier: String,
        device: String,
        wda: String,
    },
    Android {
        identifier: String,
        device: String,
        adb: PathBuf,
        wallet: Option<String>,
    },
}

impl Target {
    /// Pinned Mac2 returns true; its reference also documents a null acknowledgment.
    fn acknowledges_termination(&self, response: &serde_json::Value) -> bool {
        match self {
            Self::Macos(_) => response.is_null() || response == true,
            Self::Ios { .. } | Self::Android { .. } => response == true,
        }
    }
}

pub(crate) struct Launch {
    target: Target,
    driver: String,
    pub data: PathBuf,
    pub directory: PathBuf,
    pub validator: OsString,
}

impl Launch {
    pub(crate) fn read() -> Result<Self> {
        Self::parse(&std::env::args_os().skip(1).collect::<Vec<_>>())
    }

    fn parse(arguments: &[OsString]) -> Result<Self> {
        let [
            platform,
            driver,
            app,
            data,
            directory,
            validator,
            extra @ ..,
        ] = arguments
        else {
            return Err(Error::Configuration(USAGE.into()));
        };
        let driver = text(driver)?;
        rpc::loopback_url(&driver)?;

        let target = match (platform.to_str(), extra) {
            (Some("macos"), []) => {
                Target::Macos(text(&PathBuf::from(app).canonicalize()?.into_os_string())?)
            }
            (Some("ios"), [device, wda]) => Target::Ios {
                identifier: text(app)?,
                device: text(device)?,
                wda: text(&PathBuf::from(wda).canonicalize()?.into_os_string())?,
            },
            (Some("android"), [device, adb]) => {
                let identifier = text(app)?;
                android::validate_package(&identifier)?;
                Target::Android {
                    identifier,
                    device: text(device)?,
                    adb: PathBuf::from(adb).canonicalize()?,
                    wallet: None,
                }
            }
            (Some("android-mwa"), [device, adb, wallet]) => {
                let identifier = text(app)?;
                let wallet = text(wallet)?;
                android::validate_package(&identifier)?;
                android::validate_package(&wallet)?;
                Target::Android {
                    identifier,
                    device: text(device)?,
                    adb: PathBuf::from(adb).canonicalize()?,
                    wallet: Some(wallet),
                }
            }
            _ => return Err(Error::Configuration(USAGE.into())),
        };

        Ok(Self {
            target,
            driver,
            data: data.into(),
            directory: directory.into(),
            validator: validator.clone(),
        })
    }

    /// The generated application package installed on the explicit device.
    pub(crate) fn app_identifier(&self) -> Option<&str> {
        match &self.target {
            Target::Android { identifier, .. } => Some(identifier),
            _ => None,
        }
    }

    /// The independent wallet package selected by the MWA acceptance mode.
    pub(crate) fn wallet(&self) -> Option<&str> {
        match &self.target {
            Target::Android {
                wallet: Some(wallet),
                ..
            } => Some(wallet),
            _ => None,
        }
    }

    pub(crate) fn adb(&self) -> Option<(&Path, &str)> {
        match &self.target {
            Target::Android { adb, device, .. } => Some((adb, device)),
            _ => None,
        }
    }

    pub(crate) fn configure(&self, node: &Validator, data: &Path) -> Result<()> {
        let host = if matches!(&self.target, Target::Android { .. }) {
            "10.0.2.2"
        } else {
            "127.0.0.1"
        };

        let bytes = serde_json::to_vec(&node.guest_endpoints(host))?;
        fs::write(data.join("journey.json"), &bytes)?;

        if let Target::Android {
            identifier,
            device,
            adb,
            ..
        } = &self.target
        {
            android::configure(adb, device, identifier, &bytes)?;
        }

        Ok(())
    }

    /// Explicitly terminate this app, then require the OS driver's not-running
    /// state before another session may claim to exercise a process relaunch.
    pub(crate) fn stop_app(&self, tester: &NativeTester) -> Result<()> {
        let (driver, arguments) = match &self.target {
            Target::Macos(path) => ("macos", json!({"path": path})),
            Target::Ios { identifier, .. } => ("mobile", json!({"bundleId": identifier})),
            Target::Android { identifier, .. } => ("mobile", json!({"appId": identifier})),
        };

        let stopped = tester.native_command(&format!("{driver}: terminateApp"), &arguments)?;

        require(
            self.target.acknowledges_termination(&stopped),
            "driver did not acknowledge app termination",
        )?;
        let state = tester.native_command(&format!("{driver}: queryAppState"), &arguments)?;
        require(
            state.as_u64() == Some(APP_NOT_RUNNING),
            "app still running before relaunch",
        )
    }

    /// Explicitly terminate only the selected external wallet after the app.
    pub(crate) fn stop_wallet(&self, tester: &NativeTester) -> Result<()> {
        let Some(wallet) = self.wallet() else {
            return Ok(());
        };
        let arguments = json!({"appId": wallet});
        let running = tester.native_command("mobile: queryAppState", &arguments)?;

        if running.as_u64() == Some(APP_NOT_RUNNING) {
            return Ok(());
        }

        let stopped = tester.native_command("mobile: terminateApp", &arguments)?;

        require(
            self.target.acknowledges_termination(&stopped),
            "driver did not acknowledge wallet termination",
        )?;
        let state = tester.native_command("mobile: queryAppState", &arguments)?;
        require(
            state.as_u64() == Some(APP_NOT_RUNNING),
            "wallet still running after termination",
        )
    }

    /// Reuse installed mobile apps so their prelaunch RPC configuration survives the session.
    pub(crate) fn options(&self) -> Options {
        let (platform, application, device) = match &self.target {
            Target::Macos(path) => (Platform::Macos, Application::Path(path.clone()), None),
            Target::Ios {
                identifier, device, ..
            } => (
                Platform::Ios,
                Application::Identifier(identifier.clone()),
                Some(device.clone()),
            ),
            Target::Android {
                identifier, device, ..
            } => (
                Platform::Android,
                Application::Identifier(identifier.clone()),
                Some(device.clone()),
            ),
        };

        let mut options = Options::new(&self.driver, platform, application);
        options.device = device;
        // `prebuilt_ios_agent` raises this for iOS, so set the shared wait first.
        options.wait_seconds = UI_WAIT_SECONDS;

        if matches!(platform, Platform::Ios | Platform::Android) {
            for capability in ["appium:forceAppLaunch", "appium:shouldTerminateApp"] {
                options.capabilities.insert(capability.into(), true.into());
            }
        }

        if let Target::Ios { wda, .. } = &self.target {
            prebuilt_ios_agent(&mut options, wda);
        }

        if platform == Platform::Android {
            options
                .capabilities
                .insert("appium:appActivity".into(), ".MainActivity".into());
        }

        options.artifacts = self.directory.join("native-ui");
        options.startup_seconds = DRIVER_STARTUP_SECONDS;
        options
    }
}

/// The prebuilt runner is installed by `xcodebuild test-without-building`, and
/// the session command that launches the app waits for that cold start.
fn prebuilt_ios_agent(options: &mut Options, derived_data: &str) {
    options.command_seconds = IOS_LAUNCH_SECONDS;
    options.wait_seconds = IOS_LAUNCH_SECONDS;
    for (name, value) in [
        ("appium:usePrebuiltWDA", json!(true)),
        ("appium:derivedDataPath", json!(derived_data)),
        ("appium:showXcodeLog", json!(true)),
        ("appium:wdaLaunchTimeout", json!(WDA_LAUNCH_MS)),
        // A system banner makes `respectSystemAlerts` report SpringBoard
        // instead of the tested app, so reads inspected the wrong tree.
        ("appium:settings[respectSystemAlerts]", json!(false)),
    ] {
        options.capabilities.insert(name.into(), value);
    }
}

fn text(value: &OsString) -> Result<String> {
    let text = value
        .to_str()
        .ok_or_else(|| Error::Configuration("session identity must be UTF-8".into()))?;
    require(
        !text.trim().is_empty(),
        "session identity must not be empty",
    )?;
    Ok(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn termination_acknowledgements_match_pinned_driver_protocols() {
        let macos = Target::Macos("test.app".into());
        let ios = Target::Ios {
            identifier: "test.app".into(),
            device: "simulator".into(),
            wda: "prebuilt".into(),
        };
        let android = Target::Android {
            identifier: "test.app".into(),
            device: "emulator".into(),
            adb: "adb".into(),
            wallet: Some("wallet.app".into()),
        };

        for (response, desktop, mobile) in [
            (json!(true), true, true),
            (json!(null), true, false),
            (json!(false), false, false),
            (json!("true"), false, false),
            (json!(1), false, false),
            (json!({}), false, false),
        ] {
            assert_eq!(macos.acknowledges_termination(&response), desktop);
            assert_eq!(ios.acknowledges_termination(&response), mobile);
            assert_eq!(android.acknowledges_termination(&response), mobile);
        }
    }

    fn mobile() -> Vec<OsString> {
        [
            "ios",
            "http://127.0.0.1:14731",
            "com.leptoskit.solanawalletapp",
            "fresh-data",
            "fresh-run",
            "validator",
            "explicit-simulator",
            ".",
        ]
        .map(OsString::from)
        .into()
    }

    fn options(target: Target) -> Options {
        Launch {
            target,
            driver: "http://127.0.0.1:14731".into(),
            data: "fresh-data".into(),
            directory: "fresh-run".into(),
            validator: "validator".into(),
        }
        .options()
    }

    #[test]
    fn ios_launch_uses_the_installed_identity_without_reinstalling_its_data() {
        let launch = Launch::parse(&mobile()).unwrap();
        let options = launch.options();
        let expected_identifier = "com.leptoskit.solanawalletapp";
        assert!(matches!(options.platform, Platform::Ios));
        assert!(
            matches!(options.application, Application::Identifier(ref id) if id == expected_identifier)
        );
        assert_eq!(options.device.as_deref(), Some("explicit-simulator"));
        assert_eq!(options.command_seconds, IOS_LAUNCH_SECONDS);
        assert_eq!(options.wait_seconds, IOS_LAUNCH_SECONDS);
        assert_eq!(options.driver_command_seconds(), 180);
        assert_eq!(
            options.capabilities["appium:settings[respectSystemAlerts]"],
            false
        );
        assert_eq!(options.capabilities["appium:shouldTerminateApp"], true);
        assert_eq!(options.capabilities["appium:usePrebuiltWDA"], true);
        assert_eq!(
            options.capabilities["appium:wdaLaunchTimeout"],
            WDA_LAUNCH_MS
        );
    }

    #[test]
    fn other_platforms_keep_the_short_wait_and_no_system_alert_setting() {
        let macos = options(Target::Macos("test.app".into()));
        let android = options(Target::Android {
            identifier: "test.app".into(),
            device: "emulator".into(),
            adb: "adb".into(),
            wallet: None,
        });

        for options in [macos, android] {
            assert_eq!(options.wait_seconds, UI_WAIT_SECONDS);
            assert!(
                !options
                    .capabilities
                    .contains_key("appium:settings[respectSystemAlerts]")
            );
        }
    }

    #[test]
    fn mobile_requires_a_device_and_a_numeric_local_driver() {
        let mut arguments = mobile();
        arguments.truncate(6);
        assert!(Launch::parse(&arguments).is_err());
        arguments = mobile();
        arguments[1] = "http://example.invalid:14731".into();
        assert!(Launch::parse(&arguments).is_err());
    }
}
