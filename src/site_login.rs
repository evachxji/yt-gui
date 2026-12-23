use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use yt_downloader::cookies::{site_home_url, CookieStore};

pub const INTERNAL_LOGIN_ARG: &str = "--internal-site-login";

pub fn spawn(video_url: &str) -> Result<Receiver<Result<bool, String>>, String> {
    let home = site_home_url(video_url).ok_or("无法识别视频网站的登录地址")?;
    let executable = std::env::current_exe().map_err(|error| format!("无法定位主程序：{error}"))?;
    let app_dir = executable
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut command = Command::new(executable);
    command
        .arg(INTERNAL_LOGIN_ARG)
        .arg(home)
        .current_dir(app_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动内置登录窗口：{error}"))?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = match child.wait() {
            Ok(status) if status.success() => Ok(true),
            Ok(status) if status.code() == Some(1) => Ok(false),
            Ok(status) => Err(format!("内置登录窗口异常结束：{status}")),
            Err(error) => Err(format!("无法读取登录窗口状态：{error}")),
        };
        let _ = sender.send(result);
    });
    Ok(receiver)
}

#[cfg(windows)]
pub fn run(video_url: &str) -> Result<bool, String> {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::platform::run_return::EventLoopExtRunReturn;
    use tao::window::WindowBuilder;
    use wry::{WebContext, WebViewBuilder};
    use yt_downloader::cookies::export_netscape;

    let home = site_home_url(video_url).ok_or("无法识别视频网站的登录地址")?;
    let store = CookieStore::user()?;
    std::fs::create_dir_all(store.webview_directory())
        .map_err(|error| format!("无法创建登录数据目录：{error}"))?;
    let mut context = WebContext::new(Some(store.webview_directory()));
    let mut event_loop = EventLoop::new();
    let window = WindowBuilder::new()
        .with_title("网站登录 · 登录完成后关闭此窗口")
        .with_inner_size(LogicalSize::new(1100.0, 800.0))
        .build(&event_loop)
        .map_err(|error| format!("无法创建登录窗口：{error}"))?;
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_url(home)
        .with_clipboard(true)
        .build(&window)
        .map_err(|error| format!("无法启动内置浏览器：{error}"))?;
    let mut result = Ok(false);
    event_loop.run_return(|event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            result = (|| {
                let cookies = webview
                    .cookies()
                    .map_err(|error| format!("无法读取网站 cookies：{error}"))?;
                let exported = export_netscape(&cookies)?;
                store.save(&exported)?;
                Ok(true)
            })();
            *control_flow = ControlFlow::Exit;
        }
    });
    result
}

#[cfg(not(windows))]
pub fn run(_video_url: &str) -> Result<bool, String> {
    Err("当前系统暂不支持内置登录窗口".to_owned())
}
