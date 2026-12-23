# yt下载

原生 Rust 图形下载器。

## 使用

将以下文件放在同一目录，然后双击 `YT-Downloader.exe`：

- `YT-Downloader.exe`
- `yt-dlp.exe`
- `ffmpeg.exe`
- `node.exe`

- 智能 1080P：存在 1080P 或更高画质时优先 1080P，否则选择最高可用画质。
- 可连续提交多个任务；每个任务独立显示封面、进度、速度和状态。
- 自定义模式通过 yt-dlp JSON 格式列表读取全部分辨率及大小，确认后下载。
- 遇到 YouTube 登录/人机验证或抖音 Fresh cookies 提示时自动打开内置浏览器；登录完成后关闭窗口，当前任务自动重试。
- 视频默认下载到 EXE 所在目录。
- 底部点击「检查更新」后才检查 yt-dlp；发现新版本时显示「立即更新」。
- 更新前自动备份旧版为 `yt-dlp.exe.bak`；更新成功并校验后自动重启主程序。

工具只从主程序同级目录读取，不会内嵌或释放到 `%LOCALAPPDATA%`。

登录窗口使用系统 WebView2。网站 cookies 导出后通过 Windows DPAPI 加密保存到 `%LOCALAPPDATA%\YT-Downloader\cookies.dat`，之后的视频信息读取与下载会自动携带；yt-dlp 使用的临时明文文件会在每次任务结束后删除。

## 打包

```powershell
./package.ps1
```

也可以直接双击根目录的 `package.cmd`。脚本会自动构建 Release，并把主程序、yt-dlp、ffmpeg、node 一起复制到 `dist`。

## 验证

```powershell
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
```

`tests/` 中的真实联网测试默认忽略，可分别使用 `-- --ignored --nocapture` 运行。真实账号登录与登录后的视频下载需要人工验收。

