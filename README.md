<div align="center">

  <img src="src-tauri/icons/128x128.png" width="104" height="104" alt="Miru Logo" />

  <h1>Miru</h1>

  <p><b>轻量、极速的 Windows 应用启动器与内置 NTFS 全盘秒搜工具</b></p>

  <p>基于 <b>Rust + Tauri v2 + SolidJS + Tailwind CSS v4</b> 构建。</p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=flat-square&logo=windows11&logoColor=white" alt="Windows 10/11 x64" />
    <img src="https://img.shields.io/badge/Core-Rust%20%2B%20Tauri%20v2-F74C00?style=flat-square&logo=rust&logoColor=white" alt="Rust + Tauri v2" />
    <img src="https://img.shields.io/badge/UI-SolidJS%20%2B%20Tailwind%20v4-2C4F7C?style=flat-square&logo=solid&logoColor=white" alt="SolidJS + Tailwind CSS v4" />
    <img src="https://img.shields.io/badge/Setup-1.77%20MB%20%7C%20Exe%204.91%20MB-2563EB?style=flat-square" alt="Tiny Binary" />
    <img src="https://img.shields.io/badge/Idle%20RAM-~1.5%20MB-16A34A?style=flat-square" alt="Low Idle RAM" />
    <a href="https://github.com/Vesperlune/Miru/releases"><img src="https://img.shields.io/github/downloads/Vesperlune/Miru/total?style=flat-square&color=16A34A&label=Downloads" alt="Downloads" /></a>
    <a href="https://github.com/Vesperlune/Miru/tree/traffic-data"><img src="https://img.shields.io/endpoint?style=flat-square&url=https://raw.githubusercontent.com/Vesperlune/Miru/traffic-data/badges/clones.json" alt="Git Clones" /></a>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-0F172A?style=flat-square" alt="MIT License" /></a>
  </p>

  <p>
    <b>简体中文</b> ·
    <a href="./README_EN.md">English</a> ·
    <a href="#-核心特性">核心特性</a> ·
    <a href="#-界面预览">界面预览</a> ·
    <a href="#-快捷键与搜索语法">快捷键与语法</a> ·
    <a href="#-下载与安装">安装使用</a> ·
    <a href="./ARCHITECTURE.md">架构设计</a>
  </p>

</div>

<br />

<div align="center">
  <img src="docs/assets/demo.gif" width="860" alt="Miru 交互演示" />
</div>

---

## ✨ 核心特性

| 能力维度 | 说明 |
| :--- | :--- |
| ⚡ **极快冷启动 & 极低占用** | 无 Electron 运行时，单文件安装包仅 **1.77 MB**（主程序 **4.91 MB**）。通过零延迟任务计划登录自启，纯 Rust 托盘常驻约 **1–3 MB**；采用单 HTML 内联打包、零 IPC 初始化注入、64 图标内存缓存与三段式两阶挂起/销毁生命周期，闲置回收后冷唤醒依然跟手流畅。 |
| 🧭 **6 层全量应用发现** | 一次扫描覆盖 `SHELL:AppsFolder`（UWP / Store / 系统应用）、个人与公共开始菜单 `.lnk`、桌面快捷方式、注册表 `App Paths` 与 `Uninstall`（含 `WOW6432Node`）、Windows `ms-settings:` 系统工具及自定义目录，自动去重、提取清晰图标并过滤卸载项与安装残片。 |
| 🔤 **多音字拼音 & 防误触交互** | 支持全拼、首字母缩写（`wx` → `微信`、`jsq` → `计算器`、`vsc` → `Visual Studio Code`）及中英混合模糊匹配，结合指数衰减 **Frecency + 查询词亲和度**排序。搜索后固定优先聚焦首项、不受鼠标悬停抢焦，**单击选中 / 双击或 `Enter` 启动**，避免误触打开。 |
| 📂 **内置 NTFS MFT / USN 秒搜** | 内置受保护的本地轻量索引服务 `MiruIndexSvc`（复用主程序 `--service`），直接读取 `$MFT` 与 `$UsnJrnl` 增量日志并压缩为内存 Arena，支持毫秒级多关键词、`*.pdf`、`ext:`、时间、大小及文件名拼音检索；也可在设置中一键切换为**外接 Everything 1.4 / 1.5a IPC**。 |
| 🫧 **毛玻璃 & 看板娘** | 实时取样桌面背景生成高饱和高斯毛玻璃视效（支持 `WDA_EXCLUDEFROMCAPTURE` 防自拍与拖拽静默重采），内置浅色 / 深色自适应及自定义字体/强调色预览；搜索框右上角可选驻留“扒框 Miru”动态立绘，支持点击切跃与场景悄悄话切换。 |

---

## 🖼️ 界面预览

| 浅色毛玻璃（应用列表） | 深色极光（内置 NTFS 文件秒搜） | 外观与实时主题设置 |
| :---: | :---: | :---: |
| <img src="docs/assets/preview-light.png" alt="浅色模式预览" /> | <img src="docs/assets/preview-dark.png" alt="深色文件搜索预览" /> | <img src="docs/assets/preview-settings.png" alt="设置界面预览" /> |

---

## ⌨️ 快捷键与搜索语法

### 全局与应用检索

| 快捷键 / 操作 | 功能 |
| :--- | :--- |
| `Alt + Space` | 全局唤醒 / 隐藏启动器（可在设置中自定义） |
| `←` `↑` `↓` `→` | 在搜索结果之间移动焦点 |
| `单击` / `双击` | 单击切换选中应用；双击或按 `↵` 启动当前选中项 |
| `Ctrl + ↵` | 在 Windows 资源管理器中打开应用所在目录 |
| `Ctrl + Shift + ↵` | 以管理员权限运行应用 |
| `Alt + 1..9` | 一键快速启动前 9 项匹配应用 |

### 文件模式与高级检索

| 快捷键 / 操作 | 功能 |
| :--- | :--- |
| `Tab` 或输入 `f ` | 切换至文件搜索模式（也可在设置中启用「混合模式」） |
| `↵` / `Ctrl + ↵` | 打开选中文件 / 在资源管理器中定位并选中 |
| `Ctrl + C` / `Ctrl + Shift + C` | 复制完整路径 / 复制文件实体到剪贴板 |
| `Esc` | 清空输入 → 退出文件模式 → 隐藏窗口（或关闭设置页） |

常用类 Everything 检索语法示例：

```text
f *.pdf !Windows               # 搜索全部 PDF，排除路径包含 Windows 的结果
f ext:docx;xlsx dm:thisweek     # 检索本周内修改过的 Word / Excel 文档
f size:>50mb folder:            # 筛选超过 50 MB 的条件或仅匹配文件夹
f xmzg                          # 通过拼音首字母检索中文文件名（如 "项目整改"）
```

---

## 📦 下载与安装

### 系统要求与边界说明

- **操作系统**：**Windows 10（2004 / Build 19041 及以上）或 Windows 11 (x64)**，依赖系统 Evergreen WebView2 Runtime（Win11 及新版 Win10 已内置；NSIS 安装包会在缺失时自动引导）。低于 Win10 2004 的系统会自动降级为半透明磨砂底板。
- **文件系统范围**：内置 NTFS 引擎覆盖本机**固定本地 NTFS 分区**；如需索引 U 盘（FAT32/exFAT）、ReFS 或 SMB/NAS 网络盘，可在「设置 → 搜索与文件」切换为**外接 Everything**。
- **安装版 vs. 便携版**：建议优先使用 **NSIS 安装包**（`Miru_*_x64-setup.exe`），安装路径固定有利于 `MiruIndexSvc` 与零延迟登录自启稳定绑定，卸载时会自动清理服务、计划任务及注册表。
- **关于 SmartScreen 提示**：开源版本未购买商业代码签名证书，GitHub Actions 构建产物附带 `SHA256SUMS.txt` 校验值以供核验。

---

## 🛠️ 从源码构建与本地自检

### 环境要求

- [Node.js](https://nodejs.org/) >= 20 与 [pnpm](https://pnpm.io/) >= 9
- [Rust](https://www.rust-lang.org/) >= 1.88（`x86_64-pc-windows-msvc` 工具链）

### 常用开发与构建命令

```powershell
# 1. 安装前端依赖
pnpm install

# 2. 启动开发调试（Vite 热更新 + Tauri 原生窗口）
pnpm tauri dev

# 3. 执行与 CI 一致的全量检查（TypeScript + rustfmt + Clippy -D warnings + Rust 单测）
pnpm check

# 4. 构建前端单文件包并打包 Release 主程序与 NSIS 安装包
pnpm tauri build --bundles nsis
```

### 内置 CLI 诊断与压测工具

Release 构建完成后，可直接在命令行运行内置测试与性能基准（无头执行、不弹窗）：

```powershell
# 端到端扫描、拼音检索与去重校验
.\src-tauri\target\release\miru.exe --self-test

# 冷启动配置、缓存命中与背板采样耗时基准
.\src-tauri\target\release\miru.exe --bench-startup

# 500,000 条 NTFS 记录构建、增量 USN 与多线程检索基准
.\src-tauri\target\release\miru.exe --bench-ntfs
```

---

## 📂 项目结构与架构文档

关于三段式内存生命周期、零 IPC 冷启动流程、NTFS 服务命名管道与安全边界的完整说明，请参阅 [ARCHITECTURE.md](./ARCHITECTURE.md)。

<details>
<summary>查看仓库核心目录概览</summary>

```text
miru/
├── .github/workflows/       # Windows CI 全量校验、Tag 发布与每日 Traffic 归档
├── docs/assets/             # README 演示 GIF 与多模式截图
├── scripts/                 # 零依赖 Python 流量采集脚本（归档至 traffic-data 分支）
├── vite.config.ts           # Vite 单文件内联打包（消除冷启动多资源请求）
├── src/                     # SolidJS + TypeScript + Tailwind CSS v4 前端
│   ├── App.tsx              # 零 IPC 首屏注水、检索调度与交互状态管理
│   ├── components/          # SearchInput / MiruCompanion / AppGrid / FileList / settings/
│   └── lib/                 # ipc / config / appearance / layout / keyboard / format
└── src-tauri/               # Rust 后端 + Tauri v2 + Windows 原生子系统
    ├── windows/hooks.nsi    # NSIS 安装迁移自启与卸载清理服务钩子
    └── src/
        ├── lifecycle/       # 预创建窗口、背板采色与两阶挂起/回收策略
        ├── apps/            # 6 层应用扫描、去重、PE 校验、图标提取与目录监听
        ├── search/          # 多音字拼音 DP、nucleo 模糊匹配与 Frecency 存储
        ├── filesearch/      # 紧凑内存 Arena、二进制快照与 SIMD/Rayon 查询
        ├── ntfs_service/    # 轻量命名管道服务 MiruIndexSvc
        └── everything/      # 外接 Everything 1.4 / 1.5a WM_COPYDATA IPC 兼容层
```

</details>

---

## 🤝 参与贡献 & 开源协议

欢迎提交 Issue 或 Pull Request 一起打磨 Windows 极简桌面工具体验！

本项目基于 [MIT License](./LICENSE) 开源。
