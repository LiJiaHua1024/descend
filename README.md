# descend

简体中文 | [English](README.en.md)

`descend` 是一个运行在 Windows 上的轻量级训练 Loss 实时监控浮窗与命令行日志转发工具。无需修改训练脚本，只需用它包装训练命令或盯住日志文件，就能在屏幕角落的置顶小窗里实时查看损失曲线。

![descend HUD](docs/screenshot.png)

## 特性

- 单个原生 Windows 可执行文件，基于 Win32、Direct2D 与 DirectWrite 构建，不依赖浏览器或 Python 运行时。
- 内置 4 套按 W3C WCAG 2.1 对比度校核的配色主题（Obsidian、Paper Light、点阵网格风 Phosphor、渐变线风 Velvet Dusk），并支持独立切换 Windows 11 原生纯色、Acrylic 毛玻璃与 Mica 背景材质。
- 对训练脚本零侵入：`descend run` 会自动注入 `PYTHONUNBUFFERED=1`，原样透传标准输出与标准错误，并完整保留子进程退出码；浮窗未运行或不可达时静默降级，不打断训练。
- 同时绘制每步原始 loss 折线与 EMA 平滑单调三次曲线，支持叠加验证集 `eval_loss` / `nll`、自动裁切开头几步的高值陡降、对数纵轴切换以及历史参考曲线对比。
- 遇到 `NaN` 或非有限值时立即以红框警示；当验证集连续多次高于历史最低点且训练 loss 仍在下降时，显示温和的琥珀黄过拟合提示。
- 开箱解析 HuggingFace `transformers` / `trl` 单引号字典日志、JSONL、常见 `key=value` / `key: value` 日志以及 `tqdm` 进度条。
- 基于本地环回端口（默认 `47891`）推流；支持在 Linux / macOS 上零 Win32 依赖直接编译 CLI 转发端（`run` / `pipe` / `watch` / `demo`），配合 SSH 端口转发即可把远程 Linux GPU 服务器上的训练曲线实时拉回本地 Windows 桌面查看。

## 用法

包装训练命令：

```powershell
descend run -- uv run train.py
descend run --name qwen35-sft -- uv run scripts/train.py --epochs 3
```

通过管道接入或持续跟踪日志文件：

```powershell
uv run train.py 2>&1 | descend pipe --name exp1
descend watch train.log
```

配合 SSH 远程端口转发监控服务器训练：

```powershell
ssh -R 47891:127.0.0.1:47891 user@remote-host
```

运行无需 GPU 的合成数据演示：

```powershell
descend demo
descend demo --nan
```

## 操作与快捷键

- 全局快捷键 `Ctrl+Shift+L` 随时显示或隐藏浮窗。
- 左键单击右下角系统托盘图标切换浮窗显示状态；存在多个活跃或历史会话时，直接左键点击浮窗左上角标题即可循环切换查看。
- 右键托盘或浮窗菜单可控制始终置顶、鼠标穿透、新训练自动弹出、开头陡降自动裁切、对数纵轴、本地 NVIDIA 显卡显存/利用率显示（Show GPU Stats）、一键复制高清截图（Copy Screenshot）、切换主题与背景材质（Theme / Backdrop）、切换或置灰对比历史会话、开机自启与退出。
- 鼠标悬停浮窗右上角会显示自动裁切、对数坐标、置顶与隐藏的快捷按钮。

## 编译安装

```powershell
cargo test
cargo install --path .
```

会话历史与窗口设置保存在 `%LOCALAPPDATA%\descend\`。

## 开源协议

MIT
