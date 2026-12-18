//! Exact CLI argument preparation, without process creation or environment reads.

use super::{ConfigError, Ports, SurfnetConfig};
use solana_kit_core::Address;
use std::num::NonZeroU16;

impl SurfnetConfig {
    /// Produces pinned `surfpool start` arguments using host-selected ports and payer.
    ///
    /// Passes `--tpu-quic-port 0` so Surfpool 1.10 lets the OS assign a free UDP port
    /// rather than colliding on default UDP 8004 across local instances. Use
    /// [`Self::start_args_with_tpu_quic_port`] to pin an explicit TPU QUIC UDP port.
    ///
    /// # Errors
    /// Rejects port collisions and any changed caller-pinned port.
    /// The host remains responsible for process lifecycle, readiness and shutdown.
    pub fn start_args(&self, ports: Ports, payer: Address) -> Result<Vec<String>, ConfigError> {
        self.start_args_with_tpu_quic_port(ports, None, payer)
    }

    /// Produces pinned `surfpool start` arguments with an optional fixed TPU QUIC UDP port.
    ///
    /// Passing `None` emits `--tpu-quic-port 0` so the OS selects a free UDP port.
    /// Passing `Some(port)` emits `--tpu-quic-port <port>` after checking that `port`
    /// differs from `ports.rpc`, `ports.websocket` and `ports.studio`.
    ///
    /// # Errors
    /// Rejects port collisions, any changed caller-pinned port and payer mismatches.
    /// The host remains responsible for process lifecycle, readiness and shutdown.
    pub fn start_args_with_tpu_quic_port(
        &self,
        ports: Ports,
        tpu_quic_port: Option<NonZeroU16>,
        payer: Address,
    ) -> Result<Vec<String>, ConfigError> {
        self.validate_launch(ports, tpu_quic_port, payer)?;
        let mut arguments = self.base_args(ports, tpu_quic_port);
        self.upstream_args(&mut arguments);
        self.account_and_feature_args(&mut arguments, payer);

        Ok(arguments)
    }

    fn validate_launch(
        &self,
        ports: Ports,
        tpu_quic_port: Option<NonZeroU16>,
        payer: Address,
    ) -> Result<(), ConfigError> {
        self.validate()?;
        ports.matches(self, tpu_quic_port)?;

        if self
            .payer
            .as_ref()
            .is_some_and(|configured| configured.address() != payer)
        {
            return Err(ConfigError::ConfiguredPayerChanged);
        }

        Ok(())
    }

    fn base_args(&self, ports: Ports, tpu_quic_port: Option<NonZeroU16>) -> Vec<String> {
        let tpu_quic = tpu_quic_port.map_or_else(|| "0".into(), |port| port.to_string());

        vec![
            "start".into(),
            "--port".into(),
            ports.rpc.to_string(),
            "--ws-port".into(),
            ports.websocket.to_string(),
            "--studio-port".into(),
            ports.studio.to_string(),
            "--tpu-quic-port".into(),
            tpu_quic,
            "--host".into(),
            self.host.clone(),
            "--no-tui".into(),
            "--no-studio".into(),
            "--block-production-mode".into(),
            self.block_production_mode.cli_value().into(),
            "--slot-time".into(),
            self.slot_time_ms.to_string(),
            "--airdrop-amount".into(),
            self.airdrop_sol.to_string(),
        ]
    }

    fn account_and_feature_args(&self, arguments: &mut Vec<String>, payer: Address) {
        arguments.extend(["--airdrop".into(), payer.to_string()]);
        append_addresses(arguments, "--airdrop", &self.airdrop_addresses);
        append_addresses(arguments, "--feature", &self.enable_features);
        append_addresses(arguments, "--disable-feature", &self.disable_features);

        if self.all_features {
            arguments.push("--features-all".into());
        }

        if self.skip_blockhash_check {
            arguments.push("--skip-blockhash-check".into());
        }
    }

    fn upstream_args(&self, arguments: &mut Vec<String>) {
        if let Some(remote) = &self.remote_rpc_url {
            arguments.extend(["--rpc-url".into(), remote.clone()]);

            return;
        }

        if self.offline {
            arguments.push("--offline".into());
        }
    }
}

fn append_addresses(arguments: &mut Vec<String>, flag: &str, addresses: &[Address]) {
    for address in addresses {
        arguments.extend([flag.into(), address.to_string()]);
    }
}
