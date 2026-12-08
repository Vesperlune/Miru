#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[derive(Debug, PartialEq, Eq)]
enum CliAction {
    RunService,
    InstallService,
    UninstallService,
    RegisterAutostartElevated { sid: String, exe_path: String },
    UnregisterAutostart(Option<String>),
    MigrateAutostart,
    BenchNtfs(Option<String>),
    BenchStartup(Option<String>),
    SelfTest(Option<String>),
    RunApp { autostart: bool },
}

fn next_opt_arg(args: &[String], pos: usize) -> Option<String> {
    args.get(pos + 1).filter(|s| !s.starts_with("--")).cloned()
}

fn parse_cli_args(args: &[String]) -> CliAction {
    if args.iter().any(|a| a == "--service") {
        return CliAction::RunService;
    }
    if args.iter().any(|a| a == "--install-service") {
        return CliAction::InstallService;
    }
    if args.iter().any(|a| a == "--uninstall-service") {
        return CliAction::UninstallService;
    }
    if let Some(pos) = args
        .iter()
        .position(|a| a == "--register-autostart-elevated")
    {
        if let (Some(sid), Some(exe_path)) = (args.get(pos + 1), args.get(pos + 2)) {
            return CliAction::RegisterAutostartElevated {
                sid: sid.clone(),
                exe_path: exe_path.clone(),
            };
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--unregister-autostart") {
        return CliAction::UnregisterAutostart(next_opt_arg(args, pos));
    }
    if args.iter().any(|a| a == "--migrate-autostart") {
        return CliAction::MigrateAutostart;
    }
    if let Some(pos) = args.iter().position(|a| a == "--bench-ntfs") {
        return CliAction::BenchNtfs(next_opt_arg(args, pos));
    }
    if let Some(pos) = args.iter().position(|a| a == "--bench-startup") {
        return CliAction::BenchStartup(next_opt_arg(args, pos));
    }
    if let Some(pos) = args.iter().position(|a| a == "--self-test") {
        return CliAction::SelfTest(next_opt_arg(args, pos));
    }

    CliAction::RunApp {
        autostart: args.iter().any(|a| a == "--autostart"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match parse_cli_args(&args) {
        CliAction::RunService => {
            std::process::exit(miru_lib::ntfs_service::run_windows_service());
        }
        CliAction::InstallService => {
            std::process::exit(miru_lib::ntfs_service::cli_install_service());
        }
        CliAction::UninstallService => {
            std::process::exit(miru_lib::ntfs_service::cli_uninstall_service());
        }
        CliAction::RegisterAutostartElevated { sid, exe_path } => {
            std::process::exit(miru_lib::autostart::cli_register_autostart_elevated(
                &sid, &exe_path,
            ));
        }
        CliAction::UnregisterAutostart(sid) => {
            std::process::exit(miru_lib::autostart::cli_unregister_autostart(
                sid.as_deref(),
            ));
        }
        CliAction::MigrateAutostart => {
            std::process::exit(miru_lib::autostart::cli_migrate_autostart_silent());
        }
        CliAction::BenchNtfs(out_path) => {
            std::process::exit(miru_lib::filesearch::run_ntfs_benchmark(
                out_path.as_deref(),
            ));
        }
        CliAction::BenchStartup(out_path) => {
            std::process::exit(miru_lib::run_startup_benchmark(out_path.as_deref()));
        }
        CliAction::SelfTest(out_path) => {
            std::process::exit(miru_lib::run_self_test(out_path.as_deref()));
        }
        CliAction::RunApp { autostart } => {
            miru_lib::run_app(autostart);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| (*i).to_string()).collect()
    }

    #[test]
    fn parses_service_and_benchmark_cli_flags() {
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--service"])),
            CliAction::RunService
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--install-service"])),
            CliAction::InstallService
        );
        assert_eq!(
            parse_cli_args(&s(&[
                "miru.exe",
                "--register-autostart-elevated",
                "S-1-5-21-1001",
                r"C:\Program Files\Miru\miru.exe",
            ])),
            CliAction::RegisterAutostartElevated {
                sid: "S-1-5-21-1001".into(),
                exe_path: r"C:\Program Files\Miru\miru.exe".into(),
            }
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--unregister-autostart"])),
            CliAction::UnregisterAutostart(None)
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--unregister-autostart", "S-1-5-21-1001"])),
            CliAction::UnregisterAutostart(Some("S-1-5-21-1001".into()))
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--migrate-autostart"])),
            CliAction::MigrateAutostart
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--bench-ntfs", "out.txt"])),
            CliAction::BenchNtfs(Some("out.txt".into()))
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--bench-startup"])),
            CliAction::BenchStartup(None)
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--bench-startup", "boot.txt"])),
            CliAction::BenchStartup(Some("boot.txt".into()))
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--self-test"])),
            CliAction::SelfTest(None)
        );
        assert_eq!(
            parse_cli_args(&s(&["miru.exe", "--autostart"])),
            CliAction::RunApp { autostart: true }
        );
    }
}
