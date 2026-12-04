//! Two-pass LLVM PGO + optional LLVM-BOLT orchestration via `scripts/pgo.ps1`.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use clap::{Args, ValueEnum};

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PgoStep {
    Instrument,
    Use,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PgoProfile {
    Release,
    ReleaseMax,
}

impl PgoProfile {
    pub fn as_cargo_str(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::ReleaseMax => "release-max",
        }
    }
}

/// CLI arguments for `cargo xtask pgo`.
#[derive(Args, Debug, Clone)]
pub struct PgoArgs {
    /// PGO stage: `instrument` builds the counter exe, `use` merges profiles and optimizes.
    #[arg(long, value_enum, default_value_t = PgoStep::Use)]
    pub step: PgoStep,
    /// Cargo profile (`release` or `release-max`).
    #[arg(long, value_enum, default_value_t = PgoProfile::ReleaseMax)]
    pub profile: PgoProfile,
    /// Directory storing `.profraw` and `merged.profdata`.
    #[arg(long)]
    pub data: Option<PathBuf>,
    /// Optional Cargo target-dir override.
    #[arg(long)]
    pub target_dir: Option<PathBuf>,
    /// Attempt optional post-link `llvm-bolt` pass if `llvm-bolt` and `.fdata` are present.
    #[arg(long)]
    pub bolt: bool,
    /// Print the resolved PowerShell invocation without running it.
    #[arg(long)]
    pub dry_run: bool,
}

pub fn run(root: &Path, args: PgoArgs) -> Result<()> {
    let script = root.join("scripts").join("pgo.ps1");
    anyhow::ensure!(script.exists(), "missing {}", script.display());

    let ps_args = build_powershell_args(&script, &args);
    if args.dry_run {
        println!("powershell {}", ps_args.join(" "));
        return Ok(());
    }

    if !cfg!(windows) {
        bail!(
            "`cargo xtask pgo` drives Windows MSVC PGO via PowerShell (`scripts/pgo.ps1`); run on Windows or inspect with `--dry-run`"
        );
    }

    let status = Command::new("powershell")
        .args(&ps_args)
        .current_dir(root)
        .status()
        .context("launching scripts/pgo.ps1")?;
    anyhow::ensure!(
        status.success(),
        "scripts/pgo.ps1 failed with status {status}"
    );
    Ok(())
}

/// Builds the exact PowerShell command-line argument vector for `scripts/pgo.ps1`.
pub fn build_powershell_args(script: &Path, args: &PgoArgs) -> Vec<String> {
    let mut out = vec![
        "-NoProfile".to_string(),
        "-ExecutionPolicy".to_string(),
        "Bypass".to_string(),
        "-File".to_string(),
        script.display().to_string(),
        match args.step {
            PgoStep::Instrument => "instrument".to_string(),
            PgoStep::Use => "use".to_string(),
        },
        "-Profile".to_string(),
        args.profile.as_cargo_str().to_string(),
    ];
    if let Some(data) = &args.data {
        out.push("-Data".to_string());
        out.push(data.display().to_string());
    }
    if let Some(dir) = &args.target_dir {
        out.push("-TargetDir".to_string());
        out.push(dir.display().to_string());
    }
    if args.bolt {
        out.push("-Bolt".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_release_max_and_bolt_flags() {
        let args = PgoArgs {
            step: PgoStep::Use,
            profile: PgoProfile::ReleaseMax,
            data: Some(PathBuf::from("target/pgo-data")),
            target_dir: None,
            bolt: true,
            dry_run: true,
        };
        let cmd = build_powershell_args(Path::new("scripts/pgo.ps1"), &args);
        assert!(cmd.contains(&"use".to_string()));
        assert!(cmd.contains(&"release-max".to_string()));
        assert!(cmd.contains(&"-Bolt".to_string()));
        assert!(cmd.contains(&"target/pgo-data".to_string()));
    }
}
