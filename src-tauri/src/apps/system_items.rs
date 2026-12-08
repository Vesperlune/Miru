use crate::apps::{AppEntry, AppSource, LaunchTarget};
use crate::search::pinyin_index::compile_search_keys;

struct BuiltinSpec {
    id: &'static str,
    name: &'static str,
    subtitle: &'static str,
    target: LaunchTargetSpec,
    aliases: &'static [&'static str],
    icon_probe: Option<&'static str>,
}

enum LaunchTargetSpec {
    ShellUri(&'static str),
    Exe(&'static str, &'static str),
}

const BUILTIN_SPECS: &[BuiltinSpec] = &[
    BuiltinSpec {
        id: "sys:settings",
        name: "Windows 设置",
        subtitle: "系统设置 (ms-settings:)",
        target: LaunchTargetSpec::ShellUri("ms-settings:"),
        aliases: &["settings", "shezhi", "系统设置", "控制中心"],
        icon_probe: Some(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"),
    },
    BuiltinSpec {
        id: "sys:control",
        name: "控制面板",
        subtitle: "Control Panel",
        target: LaunchTargetSpec::Exe(r"C:\Windows\System32\control.exe", ""),
        aliases: &["control panel", "kongzhimianban", "cp"],
        icon_probe: Some(r"C:\Windows\System32\control.exe"),
    },
    BuiltinSpec {
        id: "sys:taskmgr",
        name: "任务管理器",
        subtitle: "Task Manager",
        target: LaunchTargetSpec::Exe(r"C:\Windows\System32\Taskmgr.exe", ""),
        aliases: &["taskmgr", "task manager", "renwuguanliqi"],
        icon_probe: Some(r"C:\Windows\System32\Taskmgr.exe"),
    },
    BuiltinSpec {
        id: "sys:devmgmt",
        name: "设备管理器",
        subtitle: "Device Manager",
        target: LaunchTargetSpec::Exe(r"C:\Windows\System32\mmc.exe", "devmgmt.msc"),
        aliases: &["devmgmt", "device manager", "shebeiguanliqi"],
        icon_probe: Some(r"C:\Windows\System32\devmgmt.msc"),
    },
    BuiltinSpec {
        id: "sys:regedit",
        name: "注册表编辑器",
        subtitle: "Registry Editor",
        target: LaunchTargetSpec::Exe(r"C:\Windows\regedit.exe", ""),
        aliases: &["regedit", "registry", "zhucebiao"],
        icon_probe: Some(r"C:\Windows\regedit.exe"),
    },
    BuiltinSpec {
        id: "sys:env",
        name: "环境变量",
        subtitle: "系统属性与环境变量",
        target: LaunchTargetSpec::Exe(
            r"C:\Windows\System32\rundll32.exe",
            "sysdm.cpl,EditEnvironmentVariables",
        ),
        aliases: &["env", "environment", "huanjingbianliang", "sysdm"],
        icon_probe: Some(r"C:\Windows\System32\systempropertiesadvanced.exe"),
    },
    BuiltinSpec {
        id: "sys:services",
        name: "服务",
        subtitle: "Windows Services",
        target: LaunchTargetSpec::Exe(r"C:\Windows\System32\mmc.exe", "services.msc"),
        aliases: &["services", "services.msc", "fuwu"],
        icon_probe: Some(r"C:\Windows\System32\services.msc"),
    },
    BuiltinSpec {
        id: "sys:diskmgmt",
        name: "磁盘管理",
        subtitle: "Disk Management",
        target: LaunchTargetSpec::Exe(r"C:\Windows\System32\mmc.exe", "diskmgmt.msc"),
        aliases: &["diskmgmt", "disk management", "cipanguanli"],
        icon_probe: Some(r"C:\Windows\System32\diskmgmt.msc"),
    },
    BuiltinSpec {
        id: "sys:bluetooth",
        name: "蓝牙和其他设备",
        subtitle: "系统设置 · 蓝牙",
        target: LaunchTargetSpec::ShellUri("ms-settings:bluetooth"),
        aliases: &["bluetooth", "lanya", "ly"],
        icon_probe: Some(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"),
    },
    BuiltinSpec {
        id: "sys:network",
        name: "网络和 Internet 设置",
        subtitle: "系统设置 · 网络",
        target: LaunchTargetSpec::ShellUri("ms-settings:network"),
        aliases: &["network", "wifi", "wangluo"],
        icon_probe: Some(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"),
    },
    BuiltinSpec {
        id: "sys:display",
        name: "显示设置",
        subtitle: "系统设置 · 显示与分辨率",
        target: LaunchTargetSpec::ShellUri("ms-settings:display"),
        aliases: &["display", "screen", "xianshi", "fenbianlv"],
        icon_probe: Some(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"),
    },
    BuiltinSpec {
        id: "sys:appsfeatures",
        name: "已安装的应用",
        subtitle: "系统设置 · 卸载与管理应用",
        target: LaunchTargetSpec::ShellUri("ms-settings:appsfeatures"),
        aliases: &["apps", "uninstall", "yingyong", "xiezai"],
        icon_probe: Some(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"),
    },
    BuiltinSpec {
        id: "sys:mstsc",
        name: "远程桌面连接",
        subtitle: "Remote Desktop",
        target: LaunchTargetSpec::Exe(r"C:\Windows\System32\mstsc.exe", ""),
        aliases: &["mstsc", "rdp", "remote desktop", "yuanchengzhuomian"],
        icon_probe: Some(r"C:\Windows\System32\mstsc.exe"),
    },
];

pub fn collect_system_items(icons_dir: &std::path::Path) -> Vec<AppEntry> {
    let mut items = Vec::with_capacity(BUILTIN_SPECS.len());
    for spec in BUILTIN_SPECS {
        let icon_key = crate::apps::icon::fnv1a_64_hex(spec.id);
        let icon_path = icons_dir.join(format!("{icon_key}.png"));
        if !icon_path.exists() {
            if let Some(probe) = spec.icon_probe {
                let _ = crate::apps::icon::extract_path_icon(probe, &icon_path);
            }
        }
        let launch_target = match spec.target {
            LaunchTargetSpec::ShellUri(uri) => LaunchTarget::ShellUri(uri.to_string()),
            LaunchTargetSpec::Exe(exe, args) => LaunchTarget::Win32 {
                exe: exe.to_string(),
                args: args.to_string(),
                work_dir: String::new(),
                shortcut: None,
            },
        };
        let exe_stem = match &launch_target {
            LaunchTarget::Win32 { exe, .. } => std::path::Path::new(exe)
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default(),
            _ => String::new(),
        };
        let aliases: Vec<String> = spec.aliases.iter().map(|s| (*s).to_string()).collect();
        let search_keys = compile_search_keys(spec.name, &exe_stem, &aliases);
        items.push(AppEntry {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            subtitle: spec.subtitle.to_string(),
            launch_target,
            icon_key,
            source: AppSource::SystemBuiltin,
            source_priority: 40,
            search_keys,
        });
    }
    items
}
