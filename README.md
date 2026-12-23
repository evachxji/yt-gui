# yt-gui

基于 Rust 和 yt-dlp 的 Windows 桌面视频下载器，支持多任务下载、画质选择、自定义保存位置和网站登录。

![yt-gui 程序截图：下载中、失败与已完成任务](assets/app-screenshot.jpg)

## 下载与安装

1. 从 [GitHub Releases](https://github.com/evachxji/yt-gui/releases/latest) 下载最新的 Windows ZIP 压缩包。
2. 完整解压，确保以下文件位于同一目录：
   - `YT-Downloader.exe`
   - `yt-dlp.exe`
   - `ffmpeg.exe`
   - `node.exe`
3. 双击 `YT-Downloader.exe`，无需安装。

网站登录窗口使用系统 WebView2；如果系统未安装，需要先安装 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。

## 功能

- **智能 1080P**：存在 1080P 或更高画质时优先 1080P，否则选择最高可用画质。
- **多任务下载**：连续提交多个任务，每个任务独立显示封面、进度、速度、剩余时间和状态。
- **自定义画质**：读取全部可下载分辨率与文件大小，确认后开始下载。
- **自定义保存位置**：可修改下载目录，首次使用时默认保存到桌面。
- **网站登录**：遇到 YouTube 登录/人机验证或抖音 Fresh cookies 提示时，自动打开内置浏览器；登录完成后关闭窗口，当前任务自动重试。
- **工具更新**：点击底部「检查更新」检查 yt-dlp；发现新版本时可选择立即更新，更新前自动备份旧版本。

## 使用

1. 粘贴以 `http://` 或 `https://` 开头的视频链接。
2. 选择「最高1080P」「最高」或「自定义」。
3. 如需更改保存目录，点击「修改保存位置」。
4. 点击「下载」。自定义模式还需要在读取完成后确认画质。
5. 下载完成后，任务卡显示绿色进度条和「已完成」；失败任务可点击错误信息复制详情。

## 隐私与运行文件

主程序只读取同级目录的 yt-dlp、ffmpeg 和 node，不会将这些工具释放到 `%LOCALAPPDATA%`。

网站 cookies 导出后通过 Windows DPAPI 加密保存到 `%LOCALAPPDATA%\YT-Downloader\cookies.dat`。之后的视频信息读取与下载会自动携带 cookies，yt-dlp 使用的临时明文文件会在每次任务结束后删除。

## 从源码打包

准备 Rust 工具链，并将运行文件放到项目根目录：

- `yt-dlp.exe`
- `ffmpeg.exe`
- `node/node.exe`

然后执行：

```powershell
./package.ps1
```

也可以直接双击 `package.cmd`。脚本会构建 Release，并将主程序及三个运行工具复制到 `dist/`。

## 验证

```powershell
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

`tests/` 中的真实联网测试默认忽略，可分别使用 `-- --ignored --nocapture` 运行。真实账号登录与登录后的视频下载需要人工验收。
