#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod site_login;

use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, Margin, RichText, Rounding, Stroke, Vec2,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;
use yt_downloader::worker::{self, TaskEvent};
use yt_downloader::{
    cookies::is_login_required, parse_destination, resolution_options, update_available,
    validate_url, Quality, ResolutionOption,
};

const BACKGROUND: Color32 = Color32::from_rgb(250, 249, 245); // Claude canvas
const PAPER: Color32 = Color32::from_rgb(250, 249, 245);
const INPUT: Color32 = Color32::from_rgb(250, 249, 245);
const SURFACE_SOFT: Color32 = Color32::from_rgb(245, 240, 232);
const SURFACE_CARD: Color32 = Color32::from_rgb(239, 233, 222);
const INK: Color32 = Color32::from_rgb(20, 20, 19);
const BODY: Color32 = Color32::from_rgb(61, 61, 58);
const MUTED: Color32 = Color32::from_rgb(108, 106, 100);
const MUTED_SOFT: Color32 = Color32::from_rgb(142, 139, 130);
const LINE: Color32 = Color32::from_rgb(230, 223, 216);
const LINE_SOFT: Color32 = Color32::from_rgb(235, 230, 223);
const RED: Color32 = Color32::from_rgb(204, 120, 92); // Claude warm terracotta
const RED_DARK: Color32 = Color32::from_rgb(169, 88, 62);
const RED_SOFT: Color32 = Color32::from_rgb(245, 240, 232);
const ERROR: Color32 = Color32::from_rgb(198, 69, 69);
const GREEN: Color32 = Color32::from_rgb(93, 184, 114);
const GREEN_SOFT: Color32 = Color32::from_rgb(239, 244, 233);
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon-c1.png");
const APP_ICON_UI_SIZE: f32 = 45.0;
const DOWNLOAD_DIR_CONFIG: &str = "yt-downloader-download-dir.txt";

#[derive(Clone, Copy, Eq, PartialEq)]
enum TaskState {
    Probing,
    AwaitingSelection,
    Downloading,
    Complete,
    Failed,
    Cancelled,
}

impl TaskState {
    fn label(self) -> &'static str {
        match self {
            Self::Probing => "读取信息",
            Self::AwaitingSelection => "待选择",
            Self::Downloading => "下载中",
            Self::Complete => "已完成",
            Self::Failed => "失败",
            Self::Cancelled => "已取消",
        }
    }
}

struct CustomDialog {
    task_id: u64,
    title: String,
    options: Vec<ResolutionOption>,
    selected: Option<u32>,
}

enum TaskCardAction {
    CopyDetail(String),
    Delete(u64),
}

struct DownloadTask {
    id: u64,
    url: String,
    title: String,
    receiver: Option<Receiver<TaskEvent>>,
    cancel: Arc<AtomicBool>,
    texture: Option<egui::TextureHandle>,
    detail: String,
    last_log: String,
    progress: f32,
    state: TaskState,
    output_file: Option<PathBuf>,
    output_dir: PathBuf,
    custom: bool,
    quality: Quality,
    login_required: bool,
    login_attempted: bool,
}

struct YtApp {
    icon_texture: egui::TextureHandle,
    icon_pixels_per_point: f32,
    runtime_dir: PathBuf,
    tool: PathBuf,
    ffmpeg: PathBuf,
    node: PathBuf,
    url: String,
    download_dir: PathBuf,
    quality: Quality,
    version: String,
    tasks: Vec<DownloadTask>,
    next_task_id: u64,
    custom_dialogs: std::collections::VecDeque<CustomDialog>,
    form_error: Option<String>,
    version_check: Option<Receiver<Result<String, String>>>,
    latest_version: Option<String>,
    is_current: bool,
    check_error: Option<String>,
    update_receiver: Option<Receiver<TaskEvent>>,
    update_progress: f32,
    update_detail: String,
    update_notice: Option<(String, bool)>,
    toast: Option<(String, f64)>,
    delete_task_id: Option<u64>,
    login_receiver: Option<Receiver<Result<bool, String>>>,
    login_task_id: Option<u64>,
}

impl YtApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_style(&cc.egui_ctx);
        let app_dir = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let tool = app_dir.join("yt-dlp.exe");
        let ffmpeg = app_dir.join("ffmpeg.exe");
        let node = app_dir.join("node.exe");
        let missing: Vec<&str> = [
            (&tool, "yt-dlp.exe"),
            (&ffmpeg, "ffmpeg.exe"),
            (&node, "node.exe"),
        ]
        .into_iter()
        .filter(|(path, _)| !path.is_file())
        .map(|(_, name)| name)
        .collect();
        if !missing.is_empty() {
            let _ = rfd::MessageDialog::new()
                .set_title("yt下载 无法启动")
                .set_description(format!(
                    "请将 {} 与主程序放在同一目录。",
                    missing.join("、")
                ))
                .set_level(rfd::MessageLevel::Error)
                .show();
            std::process::exit(1);
        }
        let version = worker::tool_version(&tool).unwrap_or_else(|_| "未知".to_owned());
        let icon_pixels_per_point = cc.egui_ctx.pixels_per_point();
        let icon_texture = app_icon_texture(&cc.egui_ctx);
        Self {
            icon_texture,
            icon_pixels_per_point,
            runtime_dir: app_dir.clone(),
            tool,
            ffmpeg,
            node,
            url: String::new(),
            download_dir: load_download_dir(&app_dir),
            quality: Quality::default(),
            version,
            tasks: Vec::new(),
            next_task_id: 1,
            custom_dialogs: std::collections::VecDeque::new(),
            form_error: None,
            version_check: None,
            latest_version: None,
            is_current: false,
            check_error: None,
            update_receiver: None,
            update_progress: 0.0,
            update_detail: String::new(),
            update_notice: None,
            toast: None,
            delete_task_id: None,
            login_receiver: None,
            login_task_id: None,
        }
    }

    fn has_active_downloads(&self) -> bool {
        self.tasks.iter().any(|task| task.receiver.is_some())
    }

    fn start_download(&mut self) {
        if self.update_receiver.is_some() {
            self.form_error = Some("正在更新工具，请稍候再提交".to_owned());
            return;
        }
        let url = match validate_url(&self.url) {
            Ok(url) => url.to_owned(),
            Err(error) => {
                self.form_error = Some(error.to_owned());
                return;
            }
        };
        let output_dir = self.download_dir.clone();
        let custom = self.quality == Quality::Custom;
        let (receiver, cancel) = if custom {
            worker::spawn_probe(
                self.tool.clone(),
                self.node.clone(),
                self.runtime_dir.clone(),
                url.clone(),
            )
        } else {
            worker::spawn_download(
                self.tool.clone(),
                self.ffmpeg.clone(),
                self.node.clone(),
                self.runtime_dir.clone(),
                output_dir.clone(),
                url.clone(),
                self.quality,
            )
        };
        let id = self.next_task_id;
        self.next_task_id += 1;
        self.tasks.insert(
            0,
            DownloadTask {
                id,
                url,
                title: "正在读取视频信息…".to_owned(),
                receiver: Some(receiver),
                cancel,
                texture: None,
                detail: if custom {
                    "正在读取全部可下载分辨率与文件大小".to_owned()
                } else {
                    "正在分析标题、封面与可用画质".to_owned()
                },
                last_log: String::new(),
                progress: 0.0,
                state: TaskState::Probing,
                output_file: None,
                output_dir,
                custom,
                quality: self.quality,
                login_required: false,
                login_attempted: false,
            },
        );
        self.url.clear();
        self.form_error = None;
    }

    fn choose_download_dir(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_directory(&self.download_dir)
            .pick_folder()
        else {
            return;
        };
        match save_download_dir(&self.runtime_dir, &path) {
            Ok(()) => {
                self.download_dir = path;
                self.form_error = None;
            }
            Err(error) => self.form_error = Some(error),
        }
    }

    fn start_version_check(&mut self) {
        if self.version_check.is_some() || self.update_receiver.is_some() {
            return;
        }
        self.latest_version = None;
        self.is_current = false;
        self.check_error = None;
        self.update_notice = None;
        self.version_check = Some(worker::spawn_version_check());
    }

    fn start_update(&mut self) {
        if self.update_receiver.is_some() || self.has_active_downloads() {
            return;
        }
        self.update_receiver = Some(worker::spawn_update(self.tool.clone()));
        self.update_progress = 0.0;
        self.update_detail = "正在连接 GitHub 官方发布页".to_owned();
        self.update_notice = Some(("正在更新 yt-dlp…".to_owned(), false));
        self.form_error = None;
    }

    fn receive_version_check(&mut self) {
        let result = self
            .version_check
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok());
        if let Some(result) = result {
            self.version_check = None;
            match result {
                Ok(latest) if update_available(&self.version, &latest) => {
                    self.latest_version = Some(latest)
                }
                Ok(_) => {
                    self.latest_version = None;
                    self.is_current = true;
                }
                Err(error) => self.check_error = Some(error),
            }
        }
    }

    fn receive_update(&mut self, ctx: &egui::Context) {
        let mut events = Vec::new();
        let mut finished = false;
        let mut updated_version = None;
        if let Some(receiver) = &self.update_receiver {
            while let Ok(event) = receiver.try_recv() {
                if matches!(event, TaskEvent::UpdateFinished(_)) {
                    finished = true;
                }
                events.push(event);
            }
        }
        for event in events {
            match event {
                TaskEvent::UpdateProgress { received, total } => {
                    if let Some(total) = total {
                        self.update_progress = (received as f32 / total as f32).clamp(0.0, 1.0);
                        self.update_detail =
                            format!("{} / {}", format_bytes(received), format_bytes(total));
                    } else {
                        self.update_detail = format!("已下载 {}", format_bytes(received));
                    }
                }
                TaskEvent::UpdateFinished(Ok(version)) => {
                    self.version = version.clone();
                    self.latest_version = None;
                    self.is_current = true;
                    self.check_error = None;
                    self.update_progress = 1.0;
                    self.update_notice = Some((format!("已更新到 {version}，旧版本已备份"), true));
                    updated_version = Some(version);
                }
                TaskEvent::UpdateFinished(Err(error)) => {
                    self.update_notice = Some((format!("更新失败：{error}"), false));
                }
                _ => {}
            }
        }
        if finished {
            self.update_receiver = None;
        }
        if let Some(version) = updated_version {
            self.restart_after_update(ctx, version, restart_application);
        }
    }

    fn restart_after_update(
        &mut self,
        ctx: &egui::Context,
        version: String,
        restart: impl FnOnce() -> Result<(), String>,
    ) {
        self.update_notice = Some((format!("已更新到 {version}，正在重启…"), true));
        match restart() {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(error) => {
                self.update_notice = Some((
                    format!("已更新到 {version}，但自动重启失败：{error}，请手动重新打开程序"),
                    false,
                ));
            }
        }
    }

    fn receive_login(&mut self) {
        let result = self
            .login_receiver
            .as_ref()
            .and_then(|receiver| receiver.try_recv().ok());
        let Some(result) = result else {
            return;
        };
        self.login_receiver = None;
        let task_id = self.login_task_id.take();
        match result {
            Ok(true) => {
                if let Some(task_id) = task_id {
                    self.retry_after_login(task_id);
                }
            }
            Ok(false) => {
                if let Some(task) = self.tasks.iter_mut().find(|task| Some(task.id) == task_id) {
                    task.state = TaskState::Failed;
                    task.detail = "未读取到登录 cookies，请重新下载并完成网站登录".to_owned();
                }
            }
            Err(error) => {
                if let Some(task) = self.tasks.iter_mut().find(|task| Some(task.id) == task_id) {
                    task.state = TaskState::Failed;
                    task.detail = error;
                }
            }
        }
    }

    fn start_site_login(&mut self, task_id: u64) {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == task_id) else {
            return;
        };
        match site_login::spawn(&task.url) {
            Ok(receiver) => {
                task.state = TaskState::Probing;
                task.detail = "需要网站登录：请在弹出窗口登录，完成后关闭窗口".to_owned();
                self.login_receiver = Some(receiver);
                self.login_task_id = Some(task_id);
            }
            Err(error) => {
                task.state = TaskState::Failed;
                task.detail = error;
            }
        }
    }

    fn retry_after_login(&mut self, task_id: u64) {
        let Some(task) = self.tasks.iter().find(|task| task.id == task_id) else {
            return;
        };
        let custom = task.custom;
        let quality = task.quality;
        let url = task.url.clone();
        let output_dir = task.output_dir.clone();
        let (receiver, cancel) = if custom {
            worker::spawn_probe(
                self.tool.clone(),
                self.node.clone(),
                self.runtime_dir.clone(),
                url,
            )
        } else {
            worker::spawn_download(
                self.tool.clone(),
                self.ffmpeg.clone(),
                self.node.clone(),
                self.runtime_dir.clone(),
                output_dir,
                url,
                quality,
            )
        };
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == task_id) {
            task.receiver = Some(receiver);
            task.cancel = cancel;
            task.state = TaskState::Probing;
            task.detail = "登录 cookies 已保存，正在自动重试".to_owned();
            task.login_required = false;
            task.progress = 0.0;
        }
    }

    fn receive_tasks(&mut self, ctx: &egui::Context) {
        let mut pending_dialog = None;
        let mut pending_login = None;
        for task in &mut self.tasks {
            let mut events = Vec::new();
            let mut finished = false;
            if let Some(receiver) = &task.receiver {
                while let Ok(event) = receiver.try_recv() {
                    if matches!(
                        event,
                        TaskEvent::DownloadFinished { .. } | TaskEvent::ProbeFinished(_)
                    ) {
                        finished = true;
                    }
                    events.push(event);
                }
            }
            for event in events {
                match event {
                    TaskEvent::Metadata { title, .. } => {
                        task.title = title;
                        task.detail = "视频信息已读取，准备下载".to_owned();
                        task.state = TaskState::Downloading;
                    }
                    TaskEvent::ProbeFinished(metadata) => {
                        task.title = metadata.title.clone();
                        let options = resolution_options(&metadata);
                        if options.is_empty() {
                            task.state = TaskState::Failed;
                            task.detail = "没有读取到可选择的分辨率".to_owned();
                        } else {
                            task.state = TaskState::AwaitingSelection;
                            task.detail = format!("读取到 {} 个分辨率，等待确认", options.len());
                            pending_dialog = Some(CustomDialog {
                                task_id: task.id,
                                title: metadata.title.clone(),
                                selected: options.first().map(|option| option.height),
                                options,
                            });
                        }
                    }
                    TaskEvent::Thumbnail(bytes) => {
                        task.texture = load_thumbnail(ctx, task.id, &bytes);
                    }
                    TaskEvent::Log(line) => {
                        task.login_required |= is_login_required(&line);
                        if let Some(path) = parse_destination(&line) {
                            task.output_file = Some(path);
                        }
                        task.last_log = line;
                    }
                    TaskEvent::DownloadProgress(progress) => {
                        task.progress = progress.fraction;
                        task.detail = format!(
                            "{} · {} · 剩余 {}",
                            progress.total, progress.speed, progress.eta
                        );
                        task.state = TaskState::Downloading;
                    }
                    TaskEvent::DownloadFinished { result, cancelled } => {
                        if cancelled {
                            task.state = TaskState::Cancelled;
                            task.detail = "已取消，临时文件可能保留在保存目录".to_owned();
                        } else {
                            match result {
                                Ok(()) => {
                                    task.state = TaskState::Complete;
                                    task.progress = 1.0;
                                    task.detail = task
                                        .output_file
                                        .as_ref()
                                        .map(|path| {
                                            path.file_name()
                                                .unwrap_or_default()
                                                .to_string_lossy()
                                                .into_owned()
                                        })
                                        .unwrap_or_else(|| "视频已保存为 MP4".to_owned());
                                }
                                Err(error) => {
                                    let login_required =
                                        task.login_required || is_login_required(&error);
                                    let login_available =
                                        self.login_receiver.is_none() && pending_login.is_none();
                                    if login_required && !task.login_attempted && login_available {
                                        task.login_attempted = true;
                                        task.state = TaskState::Probing;
                                        task.detail =
                                            "检测到网站要求登录，正在打开登录窗口".to_owned();
                                        pending_login = Some(task.id);
                                    } else {
                                        task.state = TaskState::Failed;
                                        task.detail = if login_required && !task.login_attempted {
                                            "网站要求登录，请在当前登录完成后重新下载".to_owned()
                                        } else if error.is_empty() {
                                            "任务已停止".to_owned()
                                        } else {
                                            error
                                        };
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            if finished {
                task.receiver = None;
            }
        }
        if let Some(dialog) = pending_dialog {
            self.custom_dialogs.push_back(dialog);
        }
        if let Some(task_id) = pending_login {
            self.start_site_login(task_id);
        }
    }

    fn confirm_custom_download(&mut self, task_id: u64, height: u32) {
        let Some(task) = self.tasks.iter().find(|task| task.id == task_id) else {
            return;
        };
        let (receiver, cancel) = worker::spawn_custom_download(
            self.tool.clone(),
            self.ffmpeg.clone(),
            self.node.clone(),
            self.runtime_dir.clone(),
            task.output_dir.clone(),
            task.url.clone(),
            height,
        );
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == task_id) {
            task.receiver = Some(receiver);
            task.cancel = cancel;
            task.state = TaskState::Downloading;
            task.detail = "已确认画质，开始下载".to_owned();
            task.progress = 0.0;
        }
    }

    fn cancel_custom_selection(&mut self, task_id: u64) {
        if let Some(task) = self.tasks.iter_mut().find(|task| task.id == task_id) {
            task.state = TaskState::Cancelled;
            task.detail = "未选择画质，下载已取消".to_owned();
        }
    }

}

fn resolve_download_dir(
    app_dir: &Path,
    configured: Option<PathBuf>,
    desktop: Option<PathBuf>,
) -> PathBuf {
    configured
        .into_iter()
        .chain(desktop)
        .find(|path| path.is_dir())
        .unwrap_or_else(|| app_dir.to_path_buf())
}

fn load_download_dir(app_dir: &Path) -> PathBuf {
    let configured = std::fs::read_to_string(app_dir.join(DOWNLOAD_DIR_CONFIG))
        .ok()
        .and_then(|text| {
            let path = PathBuf::from(text.trim());
            (!path.as_os_str().is_empty()).then_some(path)
        });
    let desktop = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .map(|profile| profile.join("Desktop"));
    resolve_download_dir(app_dir, configured, desktop)
}

fn save_download_dir(app_dir: &Path, path: &Path) -> Result<(), String> {
    let path = path
        .to_str()
        .ok_or_else(|| "保存位置包含不支持的字符".to_owned())?;
    std::fs::write(app_dir.join(DOWNLOAD_DIR_CONFIG), path)
        .map_err(|error| format!("无法记住保存位置：{error}"))
}

fn restart_application() -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|error| format!("无法定位主程序：{error}"))?;
    let app_dir = executable.parent().ok_or("无法定位主程序目录")?;
    std::process::Command::new(&executable)
        .current_dir(app_dir)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("无法启动主程序：{error}"))
}

impl Drop for YtApp {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl eframe::App for YtApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        refresh_icon_texture(ctx, &mut self.icon_texture, &mut self.icon_pixels_per_point);
        self.receive_version_check();
        self.receive_update(ctx);
        self.receive_login();
        self.receive_tasks(ctx);
        if self.has_active_downloads()
            || self.update_receiver.is_some()
            || self.version_check.is_some()
            || self.login_receiver.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        if ctx.input(|input| input.viewport().close_requested()) && self.update_receiver.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.update_notice =
                Some(("正在替换工具文件，请等待更新完成后再关闭".to_owned(), false));
        }

        egui::TopBottomPanel::bottom("update_bar")
            .exact_height(28.0)
            .frame(
                egui::Frame::none()
                    .fill(PAPER)
                    .stroke(Stroke::new(1.0, LINE))
                    .inner_margin(Margin::symmetric(30.0, 1.0)),
            )
            .show(ctx, |ui| self.update_bar(ui));
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BACKGROUND)
                    .inner_margin(Margin::symmetric(34.0, 22.0)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(
                        egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                    )
                    .show(ui, |ui| {
                        self.download_form(ui);
                        if self.update_receiver.is_some() || self.update_notice.is_some() {
                            ui.add_space(12.0);
                            self.update_progress_card(ui);
                        }
                        ui.add_space(20.0);
                        self.task_list(ui);
                    });
            });
        self.custom_quality_dialog(ctx);
        self.delete_confirm_dialog(ctx);
        self.toast_overlay(ctx);
        if ctx.input(|input| input.key_pressed(egui::Key::Enter) && input.modifiers.command) {
            self.start_download();
        }
    }
}

impl YtApp {
    fn download_form(&mut self, ui: &mut egui::Ui) {
        egui::Frame::none()
            .fill(SURFACE_SOFT)
            .stroke(Stroke::new(1.0, LINE_SOFT))
            .rounding(Rounding::same(12.0))
            .inner_margin(Margin::symmetric(20.0, 12.0))
            .show(ui, |ui| {
                let download_text =
                    egui::WidgetText::from(RichText::new("下载").size(14.0).strong().color(PAPER));
                let location_text =
                    egui::WidgetText::from(RichText::new("修改保存位置").size(11.5).color(MUTED));
                let download_width = 56.0;
                let item_spacing = ui.spacing().item_spacing.x;
                let input_height = 45.0;
                let icon_size = Vec2::splat(APP_ICON_UI_SIZE);
                let field_width =
                    (ui.available_width() - icon_size.x - download_width - 2.0 * item_spacing)
                        .max(180.0);

                ui.horizontal(|ui| {
                    let (_, icon_slot) = ui.allocate_space(Vec2::new(icon_size.x, input_height));
                    let (_, input_box_rect) =
                        ui.allocate_space(Vec2::new(field_width, input_height));
                    ui.painter().rect(
                        input_box_rect,
                        Rounding::same(8.0),
                        INPUT,
                        Stroke::new(1.0, LINE),
                    );
                    let icon_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(icon_slot.center().x, input_box_rect.center().y),
                        icon_size,
                    );
                    ui.painter().image(
                        self.icon_texture.id(),
                        icon_rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );

                    let clear_size = Vec2::new(28.0, input_height - 10.0);
                    let clear_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(
                            input_box_rect.right() - 6.0 - clear_size.x / 2.0,
                            input_box_rect.center().y,
                        ),
                        clear_size,
                    );
                    let text_rect = egui::Rect::from_min_max(
                        egui::Pos2::new(input_box_rect.left() + 12.0, input_box_rect.top() + 5.0),
                        egui::Pos2::new(clear_rect.left(), input_box_rect.bottom() - 5.0),
                    );
                    let edit = egui::TextEdit::singleline(&mut self.url)
                        .hint_text(RichText::new("请填写视频链接").color(MUTED))
                        .vertical_align(egui::Align::Center)
                        .frame(false)
                        .font(egui::TextStyle::Body)
                        .margin(Margin::ZERO)
                        .desired_width(text_rect.width());
                    let mut input_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));
                    input_ui.put(text_rect, edit);

                    let show_clear =
                        !self.url.is_empty() && ui.rect_contains_pointer(input_box_rect);
                    if show_clear {
                        let clear =
                            egui::Button::new(RichText::new("×").size(17.0).color(MUTED_SOFT))
                                .frame(false);
                        let mut clear_ui =
                            ui.new_child(egui::UiBuilder::new().max_rect(clear_rect));
                        if clear_ui
                            .put(clear_rect, clear)
                            .on_hover_text("清空链接")
                            .clicked()
                        {
                            self.url.clear();
                            self.form_error = None;
                        }
                    }

                    let download = egui::Button::new(download_text)
                        .fill(if self.update_receiver.is_some() {
                            MUTED
                        } else {
                            RED
                        })
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0));
                    if ui
                        .add_enabled_ui(self.update_receiver.is_none(), |ui| {
                            ui.add_sized([download_width, input_height], download)
                        })
                        .inner
                        .clicked()
                    {
                        self.start_download();
                    }
                });
                ui.add_space(6.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        field_label(ui, "清晰度");
                        ui.add_space(8.0);
                        ui.radio_value(&mut self.quality, Quality::Highest1080, "最高1080P");
                        ui.add_space(8.0);
                        ui.radio_value(&mut self.quality, Quality::Highest, "最高");
                        ui.add_space(8.0);
                        ui.radio_value(&mut self.quality, Quality::Custom, "自定义");
                        ui.add_space((ui.available_width() - 88.0).max(0.0));
                        let choose_location = egui::Button::new(location_text)
                            .fill(INPUT)
                            .stroke(Stroke::new(1.0, LINE))
                            .rounding(Rounding::same(8.0));
                        let location_response = ui
                            .scope(|ui| {
                                ui.spacing_mut().button_padding.x = 8.0;
                                ui.add_sized([88.0, 24.0], choose_location)
                            })
                            .inner;
                        if location_response
                            .on_hover_text(format!("当前保存位置：{}", self.download_dir.display()))
                            .clicked()
                        {
                            self.choose_download_dir();
                        }
                    },
                );
                if let Some(error) = &self.form_error {
                    ui.add_space(8.0);
                    ui.label(RichText::new(error).size(11.5).color(ERROR));
                }
            });
    }

    fn custom_quality_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.custom_dialogs.pop_front() else {
            return;
        };
        let cover_texture = self
            .tasks
            .iter()
            .find(|task| task.id == dialog.task_id)
            .and_then(|task| task.texture.clone());
        let mut cancel = false;
        let mut confirm = false;
        egui::Window::new("")
            .title_bar(false)
            .fade_in(false)
            .movable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .default_width(496.0)
            .frame(
                egui::Frame::none()
                    .fill(PAPER)
                    .stroke(Stroke::new(1.0, LINE))
                    .rounding(Rounding::same(14.0))
                    .inner_margin(Margin::symmetric(18.0, 16.0)),
            )
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.spacing_mut().item_spacing.y = 6.0;

                let cover_size = Vec2::new(156.0, 87.75);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;
                    let (_, cover_rect) = ui.allocate_space(cover_size);
                    ui.painter().rect(
                        cover_rect,
                        Rounding::same(8.0),
                        Color32::from_rgb(52, 50, 46),
                        Stroke::NONE,
                    );
                    if let Some(texture) = &cover_texture {
                        ui.painter().image(
                            texture.id(),
                            cover_rect,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        let center = cover_rect.center();
                        ui.painter()
                            .circle_filled(center, 14.0, Color32::from_rgb(72, 69, 63));
                        ui.painter().add(egui::Shape::convex_polygon(
                            vec![
                                center + Vec2::new(-3.0, -6.0),
                                center + Vec2::new(6.0, 0.0),
                                center + Vec2::new(-3.0, 6.0),
                            ],
                            PAPER,
                            Stroke::NONE,
                        ));
                    }
                    let title_width = ui.available_width().max(120.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(title_width, cover_size.y),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&dialog.title).size(14.0).strong().color(INK),
                                )
                                .wrap(),
                            );
                        },
                    );
                });

                egui::ScrollArea::vertical()
                    .max_height(214.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let list_width = ui.available_width();
                        let header_font = egui::FontId::new(11.0, FontFamily::Proportional);
                        let row_font = egui::FontId::new(13.0, FontFamily::Proportional);
                        let (header_rect, _) = ui
                            .allocate_exact_size(Vec2::new(list_width, 18.0), egui::Sense::hover());
                        ui.painter().text(
                            egui::Pos2::new(header_rect.left() + 34.0, header_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            "画质",
                            header_font.clone(),
                            MUTED,
                        );
                        ui.painter().text(
                            egui::Pos2::new(header_rect.right() - 14.0, header_rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            "大小",
                            header_font,
                            MUTED,
                        );

                        for option in &dialog.options {
                            let selected = dialog.selected == Some(option.height);
                            let (row_rect, response) = ui.allocate_exact_size(
                                Vec2::new(list_width, 38.0),
                                egui::Sense::click(),
                            );
                            let (bg, border) = if selected {
                                (Color32::from_rgb(250, 236, 229), Stroke::new(1.0, RED))
                            } else if response.hovered() {
                                (SURFACE_CARD, Stroke::new(1.0, LINE_SOFT))
                            } else {
                                (SURFACE_SOFT, Stroke::new(1.0, LINE_SOFT))
                            };
                            ui.painter().rect(row_rect, Rounding::same(8.0), bg, border);

                            let radio_center =
                                egui::Pos2::new(row_rect.left() + 18.0, row_rect.center().y);
                            ui.painter().circle_stroke(
                                radio_center,
                                7.0,
                                Stroke::new(1.2, if selected { RED } else { MUTED_SOFT }),
                            );
                            if selected {
                                ui.painter().circle_filled(radio_center, 3.8, RED);
                            }
                            ui.painter().text(
                                egui::Pos2::new(row_rect.left() + 34.0, row_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!("{}P", option.height),
                                row_font.clone(),
                                INK,
                            );
                            let mut size_text = option
                                .size
                                .map(format_bytes)
                                .unwrap_or_else(|| "大小未知".to_owned());
                            if option.approximate && option.size.is_some() {
                                size_text = format!("~ {size_text}");
                            }
                            ui.painter().text(
                                egui::Pos2::new(row_rect.right() - 14.0, row_rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                size_text,
                                row_font.clone(),
                                if selected { BODY } else { MUTED },
                            );
                            if response.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if response.clicked() {
                                dialog.selected = Some(option.height);
                            }
                        }
                    });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let confirm_button = egui::Button::new(
                        RichText::new("确认下载").size(12.5).strong().color(PAPER),
                    )
                    .small()
                    .fill(RED)
                    .stroke(Stroke::NONE)
                    .rounding(Rounding::same(8.0));
                    if ui
                        .add_enabled_ui(dialog.selected.is_some(), |ui| {
                            ui.add_sized([96.0, 32.0], confirm_button)
                        })
                        .inner
                        .clicked()
                    {
                        confirm = true;
                    }
                    let cancel_button =
                        egui::Button::new(RichText::new("取消").size(12.5).color(BODY))
                            .small()
                            .fill(SURFACE_SOFT)
                            .stroke(Stroke::new(1.0, LINE_SOFT))
                            .rounding(Rounding::same(8.0));
                    if ui.add_sized([72.0, 32.0], cancel_button).clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel {
            self.cancel_custom_selection(dialog.task_id);
        } else if confirm {
            if let Some(height) = dialog.selected {
                self.confirm_custom_download(dialog.task_id, height);
            }
        } else {
            self.custom_dialogs.push_front(dialog);
        }
    }

    fn delete_confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(task_id) = self.delete_task_id else {
            return;
        };
        if !self.tasks.iter().any(|task| task.id == task_id) {
            self.delete_task_id = None;
            return;
        }
        let mut cancel = false;
        let mut confirm = false;
        egui::Window::new(RichText::new("删除记录").size(18.0).strong().color(INK))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .collapsible(false)
            .resizable(false)
            .default_width(320.0)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(PAPER)
                    .rounding(Rounding::same(12.0)),
            )
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("确定要删除这条记录吗？")
                        .size(13.0)
                        .color(INK),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("仅删除卡片，不会删除本地视频文件。")
                        .size(11.5)
                        .color(MUTED),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.button(RichText::new("取消").color(MUTED)).clicked() {
                        cancel = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let button =
                            egui::Button::new(RichText::new("确认删除").strong().color(PAPER))
                                .fill(RED)
                                .rounding(Rounding::same(8.0))
                                .min_size(Vec2::new(96.0, 32.0));
                        if ui.add(button).clicked() {
                            confirm = true;
                        }
                    });
                });
            });
        if confirm {
            self.remove_task(task_id);
            self.delete_task_id = None;
        } else if cancel {
            self.delete_task_id = None;
        }
    }

    fn toast_overlay(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, expiry)| now >= *expiry)
        {
            self.toast = None;
            return;
        }
        let Some((message, _)) = &self.toast else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(50));
        egui::Area::new(egui::Id::new("copy_toast"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -36.0))
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(INK)
                    .rounding(Rounding::same(8.0))
                    .inner_margin(Margin::symmetric(14.0, 9.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(message).size(12.0).color(PAPER));
                    });
            });
    }

    fn update_progress_card(&self, ui: &mut egui::Ui) {
        let success = self
            .update_notice
            .as_ref()
            .is_some_and(|(_, success)| *success)
            && self.update_receiver.is_none();
        let failed = self
            .update_notice
            .as_ref()
            .is_some_and(|(message, _)| message.starts_with("更新失败"))
            && self.update_receiver.is_none();
        let fill = if success {
            GREEN_SOFT
        } else if failed {
            RED_SOFT
        } else {
            PAPER
        };
        card(ui, fill, LINE, |ui| {
            if let Some((message, _)) = &self.update_notice {
                ui.label(RichText::new(message).size(13.0).strong().color(if failed {
                    RED_DARK
                } else if success {
                    GREEN
                } else {
                    INK
                }));
            }
            if self.update_receiver.is_some() {
                ui.add_space(4.0);
                ui.label(RichText::new(&self.update_detail).size(11.5).color(MUTED));
                ui.add_space(7.0);
                ui.add(
                    egui::ProgressBar::new(self.update_progress)
                        .fill(RED)
                        .rounding(Rounding::same(4.0))
                        .desired_height(6.0),
                );
            }
        });
    }

    fn update_bar(&mut self, ui: &mut egui::Ui) {
        ui.allocate_ui_with_layout(
            ui.available_size(),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    RichText::new(format!("yt-dlp {}", self.version))
                        .size(11.5)
                        .strong()
                        .color(INK),
                );
                if self.version_check.is_some() {
                    ui.label(RichText::new("正在检查…").size(10.5).color(MUTED));
                } else {
                    let check =
                        egui::Button::new(RichText::new("检查更新").size(10.5).color(MUTED))
                            .frame(false);
                    if ui
                        .add_enabled(self.update_receiver.is_none(), check)
                        .clicked()
                    {
                        self.start_version_check();
                    }
                }
                if let Some(latest) = &self.latest_version {
                    ui.label(
                        RichText::new(format!("· 新版本 {latest}"))
                            .size(10.5)
                            .color(RED_DARK),
                    );
                } else if self.check_error.is_some() {
                    ui.label(RichText::new("· 检查失败，请重试").size(10.5).color(MUTED));
                } else if self.version_check.is_none() && self.update_notice.is_none() {
                    // No automatic check: keep the footer quiet until the user asks.
                }
                if self.is_current {
                    ui.label(RichText::new("· 已是最新版本").size(10.5).color(MUTED));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.latest_version.is_some() {
                        let enabled =
                            !self.has_active_downloads() && self.update_receiver.is_none();
                        let button = egui::Button::new(
                            RichText::new("立即更新")
                                .size(11.5)
                                .strong()
                                .color(if enabled { PAPER } else { MUTED }),
                        )
                        .fill(if enabled { INK } else { INPUT })
                        .stroke(Stroke::NONE)
                        .rounding(Rounding::same(8.0))
                        .min_size(Vec2::new(96.0, 24.0));
                        let response = ui.add_enabled(enabled, button);
                        if !enabled && self.has_active_downloads() {
                            response.clone().on_hover_text("下载任务结束后即可更新");
                        }
                        if response.clicked() {
                            self.start_update();
                        }
                    }
                });
            },
        );
    }

    fn task_list(&mut self, ui: &mut egui::Ui) {
        if self.tasks.is_empty() {
            return;
        }
        let mut actions = Vec::new();
        for task in &mut self.tasks {
            if let Some(action) = Self::task_card(ui, task) {
                actions.push(action);
            }
            ui.add_space(8.0);
        }
        for action in actions {
            match action {
                TaskCardAction::CopyDetail(detail) => {
                    ui.ctx().copy_text(detail);
                    let expires_at = ui.ctx().input(|input| input.time) + 2.0;
                    self.toast = Some(("已复制到剪切板".to_owned(), expires_at));
                }
                TaskCardAction::Delete(id) => self.delete_task_id = Some(id),
            }
        }
    }

    fn remove_task(&mut self, task_id: u64) {
        if let Some(index) = self.tasks.iter().position(|task| task.id == task_id) {
            self.tasks[index].cancel.store(true, Ordering::Relaxed);
            self.tasks.remove(index);
        }
        self.custom_dialogs
            .retain(|dialog| dialog.task_id != task_id);
    }

    fn task_card(ui: &mut egui::Ui, task: &mut DownloadTask) -> Option<TaskCardAction> {
        let fill = match task.state {
            TaskState::Failed => RED_SOFT,
            TaskState::Complete => GREEN_SOFT,
            _ => PAPER,
        };
        let mut action = None;
        egui::Frame::none()
            .fill(fill)
            .stroke(Stroke::new(1.0, LINE_SOFT))
            .rounding(Rounding::same(10.0))
            .inner_margin(Margin {
                left: 12.0,
                right: 10.0,
                top: 9.0,
                bottom: 9.0,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    thumbnail(ui, task);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let title_width = (ui.available_width() - 104.0).max(0.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(title_width, 20.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&task.title)
                                                .size(12.5)
                                                .strong()
                                                .color(INK),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let close = egui::Button::new(
                                        RichText::new("×").size(14.0).color(MUTED),
                                    )
                                    .frame(false);
                                    if ui
                                        .add_sized([20.0, 20.0], close)
                                        .on_hover_text("删除记录")
                                        .clicked()
                                    {
                                        action = Some(TaskCardAction::Delete(task.id));
                                    }
                                    let status_color = match task.state {
                                        TaskState::Complete => GREEN,
                                        TaskState::Failed => ERROR,
                                        _ => MUTED,
                                    };
                                    status_pill(ui, task.state.label(), status_color);
                                },
                            );
                        });
                        if task.state == TaskState::Probing {
                            ui.horizontal(|ui| {
                                loading_spinner(ui);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.add_sized([60.0, 28.0], cancel_button()).clicked() {
                                            task.cancel.store(true, Ordering::Relaxed);
                                            task.detail = "正在取消任务…".to_owned();
                                        }
                                    },
                                );
                            });
                            return;
                        }
                        if task.state != TaskState::Complete {
                            let label = egui::Label::new(
                                RichText::new(&task.detail).size(10.5).color(MUTED),
                            )
                            .truncate();
                            if task.state == TaskState::Failed {
                                let response = ui
                                    .add(label.sense(egui::Sense::click()))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("点击复制完整错误信息");
                                if response.clicked() {
                                    action = Some(TaskCardAction::CopyDetail(task.detail.clone()));
                                }
                            } else {
                                ui.add(label);
                            }
                        }
                        if matches!(task.state, TaskState::Failed | TaskState::Cancelled) {
                            return;
                        }
                        let color = if task.state == TaskState::Complete {
                            GREEN
                        } else {
                            RED
                        };
                        let bar = egui::ProgressBar::new(task.progress)
                            .fill(color)
                            .rounding(Rounding::same(3.0))
                            .desired_height(4.0);
                        ui.add(bar);
                        ui.horizontal(|ui| {
                            if task.state != TaskState::Complete {
                                let progress_text = match task.state {
                                    TaskState::AwaitingSelection => "等待选择分辨率".to_owned(),
                                    _ => format!("{:.1}%", task.progress * 100.0),
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(progress_text).size(10.0).color(MUTED),
                                    )
                                    .truncate(),
                                );
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if task.receiver.is_some() {
                                        if ui.add_sized([60.0, 28.0], cancel_button()).clicked() {
                                            task.cancel.store(true, Ordering::Relaxed);
                                            task.detail = "正在取消任务…".to_owned();
                                        }
                                    }
                                },
                            );
                        });
                    });
                });
            });
        action
    }
}

fn display_family() -> FontFamily {
    FontFamily::Name("claude-display".into())
}

const SCRIPT_FALLBACK_FONTS: [(&str, &str); 4] = [
    // Latin Extended / Vietnamese / Greek / Cyrillic / Arabic / Hebrew
    ("segoe-ui-script", r"C:\Windows\Fonts\segoeui.ttf"),
    // Korean Hangul syllables and Hangul Jamo
    ("malgun-gothic-script", r"C:\Windows\Fonts\malgun.ttf"),
    // Thai and additional Arabic/Hebrew coverage
    ("tahoma-script", r"C:\Windows\Fonts\tahoma.ttf"),
    // Devanagari, Bengali, Tamil and other Indic scripts
    ("nirmala-script", r"C:\Windows\Fonts\Nirmala.ttc"),
];

fn apply_multilingual_fonts(fonts: &mut FontDefinitions) {
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\msyh.ttc") {
        fonts
            .font_data
            .insert("yahei".to_owned(), FontData::from_owned(bytes));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "yahei".to_owned());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "yahei".to_owned());
    }

    let mut script_names = Vec::new();
    for (name, path) in SCRIPT_FALLBACK_FONTS {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_owned(), FontData::from_owned(bytes));
            script_names.push(name.to_owned());
        }
    }
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = fonts.families.entry(family).or_default();
        let insert_at = list
            .iter()
            .position(|name| name == "yahei")
            .map(|i| i + 1)
            .unwrap_or(0);
        for (offset, name) in script_names.iter().enumerate() {
            if !list.contains(name) {
                list.insert(insert_at + offset, name.clone());
            }
        }
    }

    let mut display_fonts = if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\georgia.ttf") {
        fonts
            .font_data
            .insert("claude-serif".to_owned(), FontData::from_owned(bytes));
        vec!["claude-serif".to_owned(), "yahei".to_owned()]
    } else {
        vec!["yahei".to_owned()]
    };
    display_fonts.extend(script_names);
    fonts.families.insert(display_family(), display_fonts);
}

fn configure_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    apply_multilingual_fonts(&mut fonts);
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::light();
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 9.0);
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::new(14.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::new(24.0, display_family()),
    );
    style.visuals.override_text_color = Some(BODY);
    style.visuals.faint_bg_color = SURFACE_SOFT;
    style.visuals.extreme_bg_color = PAPER;
    style.visuals.code_bg_color = SURFACE_SOFT;
    style.visuals.window_fill = PAPER;
    style.visuals.window_stroke = Stroke::new(1.0, LINE);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, BODY);
    style.visuals.widgets.inactive.bg_fill = PAPER;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, BODY);
    style.visuals.widgets.hovered.bg_fill = SURFACE_CARD;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, RED);
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, INK);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0, RED_DARK);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0, INK);
    style.visuals.selection.bg_fill = SURFACE_CARD;
    style.visuals.selection.stroke = Stroke::new(1.0, INK);
    ctx.set_style(style);
}

fn load_thumbnail(ctx: &egui::Context, id: u64, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let image = image::load_from_memory(bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &image);
    Some(ctx.load_texture(
        format!("task-thumbnail-{id}"),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

fn thumbnail(ui: &mut egui::Ui, task: &DownloadTask) {
    let size = Vec2::new(96.0, 54.0);
    if let Some(texture) = &task.texture {
        ui.add(
            egui::Image::new((texture.id(), size))
                .fit_to_exact_size(size)
                .rounding(Rounding::same(8.0)),
        );
    } else {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        ui.painter()
            .rect_filled(rect, Rounding::same(8.0), Color32::from_rgb(52, 50, 46));
        let center = rect.center();
        ui.painter()
            .circle_filled(center, 11.0, Color32::from_rgb(72, 69, 63));
        ui.painter().add(egui::Shape::convex_polygon(
            vec![
                center + Vec2::new(-2.5, -4.5),
                center + Vec2::new(5.0, 0.0),
                center + Vec2::new(-2.5, 4.5),
            ],
            PAPER,
            Stroke::NONE,
        ));
    }
}

fn loading_spinner(ui: &mut egui::Ui) {
    let size = 20.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let center = rect.center();
    let radius = size / 2.0 - 2.5;
    ui.painter()
        .circle_stroke(center, radius, Stroke::new(2.0, LINE));
    let start = (ui.ctx().input(|input| input.time) * 4.0) as f32;
    let sweep = std::f32::consts::TAU * 0.75;
    let points: Vec<egui::Pos2> = (0..=24)
        .map(|i| {
            let angle = start + i as f32 / 24.0 * sweep;
            center + radius * egui::vec2(angle.cos(), angle.sin())
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(2.5, RED)));
    ui.ctx().request_repaint_after(Duration::from_millis(32));
}

fn cancel_button() -> egui::Button<'static> {
    egui::Button::new(RichText::new("取消").size(12.0).color(PAPER))
        .small()
        .fill(MUTED)
        .stroke(Stroke::NONE)
        .rounding(Rounding::same(8.0))
}

fn card(ui: &mut egui::Ui, fill: Color32, stroke: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .rounding(Rounding::same(12.0))
        .inner_margin(Margin::same(20.0))
        .show(ui, |ui| add(ui));
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).strong().color(BODY));
}

fn status_pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::none()
        .fill(SURFACE_SOFT)
        .rounding(Rounding::same(9.0))
        .inner_margin(Margin {
            left: 8.0,
            right: 8.0,
            top: 3.0,
            bottom: 3.0,
        })
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

fn app_icon_image() -> image::RgbaImage {
    image::load_from_memory(APP_ICON_PNG)
        .expect("embedded C1 icon must be a valid PNG")
        .to_rgba8()
}

fn app_icon_ui_image(pixels_per_point: f32) -> image::RgbaImage {
    let target = (APP_ICON_UI_SIZE * pixels_per_point).round().max(1.0) as u32;
    let image = app_icon_image();
    if image.width() == target {
        image
    } else {
        image::imageops::resize(
            &image,
            target,
            target,
            image::imageops::FilterType::Lanczos3,
        )
    }
}

fn app_icon_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let image = app_icon_ui_image(ctx.pixels_per_point());
    let size = [image.width() as usize, image.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, &image);
    ctx.load_texture("app-icon-c1", image, egui::TextureOptions::LINEAR)
}

fn refresh_icon_texture(
    ctx: &egui::Context,
    texture: &mut egui::TextureHandle,
    pixels_per_point: &mut f32,
) {
    let current = ctx.pixels_per_point();
    if *pixels_per_point != current {
        *texture = app_icon_texture(ctx);
        *pixels_per_point = current;
    }
}

fn app_icon() -> egui::IconData {
    let image = app_icon_image();
    #[cfg(windows)]
    let image = image::imageops::resize(&image, 32, 32, image::imageops::FilterType::Lanczos3);
    let (width, height) = image.dimensions();
    egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

fn viewport_builder() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("yt下载")
        .with_inner_size([560.0, 560.0])
        .with_min_inner_size([560.0, 400.0])
        .with_max_inner_size([560.0, 10000.0])
        .with_maximize_button(false)
        .with_resizable(true)
        .with_icon(app_icon())
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(site_login::INTERNAL_LOGIN_ARG) {
        let result = args
            .get(2)
            .ok_or_else(|| "缺少网站登录地址".to_owned())
            .and_then(|url| site_login::run(url));
        let exit_code = match &result {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(error) => {
                let _ = rfd::MessageDialog::new()
                    .set_title("网站登录失败")
                    .set_description(error)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
                2
            }
        };
        std::process::exit(exit_code);
    }
    let options = eframe::NativeOptions {
        viewport: viewport_builder(),
        ..Default::default()
    };
    eframe::run_native(
        "yt下载",
        options,
        Box::new(|cc| Ok(Box::new(YtApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_icon_is_sampled_once_from_the_master_at_physical_size() {
        for (scale, size) in [(1.0, 45), (1.25, 56), (1.5, 68), (2.0, 90)] {
            let image = app_icon_ui_image(scale);
            let expected = image::imageops::resize(
                &app_icon_image(),
                size,
                size,
                image::imageops::FilterType::Lanczos3,
            );
            assert_eq!(image, expected);
        }
    }

    #[test]
    fn ui_icon_is_regenerated_when_dpi_changes() {
        let context = egui::Context::default();
        context.set_pixels_per_point(1.0);
        let mut scale = 1.0;
        let mut texture = app_icon_texture(&context);
        assert_eq!(texture.size(), [45, 45]);
        context.set_pixels_per_point(1.25);
        let _ = context.run(Default::default(), |_| {});
        refresh_icon_texture(&context, &mut texture, &mut scale);
        assert_eq!(texture.size(), [56, 56]);
        assert_eq!(scale, 1.25);
    }

    #[test]
    fn window_icon_has_consistent_dimensions_and_a_windows_small_size() {
        let icon = app_icon();
        assert_eq!(
            icon.rgba.len(),
            icon.width as usize * icon.height as usize * 4
        );
        #[cfg(windows)]
        assert_eq!((icon.width, icon.height), (32, 32));
    }

    #[test]
    fn window_has_fixed_width_and_vertical_resize() {
        let viewport = viewport_builder();
        assert_eq!(viewport.min_inner_size.map(|size| size.x), Some(560.0));
        assert_eq!(viewport.max_inner_size.map(|size| size.x), Some(560.0));
        assert!(viewport.max_inner_size.unwrap().y > viewport.inner_size.unwrap().y);
        assert_eq!(viewport.resizable, Some(true));
        assert_eq!(viewport.maximize_button, Some(false));
    }

    #[test]
    fn default_window_fits_three_download_cards() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        app.tasks = vec![
            sample_task(1, TaskState::Complete),
            sample_task(2, TaskState::Complete),
            sample_task(3, TaskState::Complete),
        ];
        let window_height = viewport_builder().inner_size.unwrap().y;
        let mut content_height = 0.0;
        let mut available_height = 0.0;
        let _ = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(560.0, window_height),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::TopBottomPanel::bottom("update_bar")
                    .exact_height(28.0)
                    .show(ctx, |_ui| {});
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(Margin::symmetric(34.0, 22.0)))
                    .show(ctx, |ui| {
                        let scroll = egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(
                                egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| {
                                app.download_form(ui);
                                ui.add_space(20.0);
                                app.task_list(ui);
                            });
                        content_height = scroll.content_size.y;
                        available_height = scroll.inner_rect.height();
                    });
            },
        );
        assert!(
            content_height <= available_height + 1.0,
            "three cards need {content_height}px, only {available_height}px available"
        );
    }

    #[test]
    fn hidden_scrollbar_still_scrolls_with_the_mouse_wheel() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        app.tasks = (1..=6)
            .map(|id| sample_task(id, TaskState::Complete))
            .collect();
        let mut offset_y = 0.0;
        let frames = [
            vec![egui::Event::PointerMoved(egui::pos2(280.0, 200.0))],
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, -3.0),
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in frames {
            let _ = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(560.0, 400.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let scroll = egui::ScrollArea::vertical()
                            .scroll_bar_visibility(
                                egui::containers::scroll_area::ScrollBarVisibility::AlwaysHidden,
                            )
                            .show(ui, |ui| app.task_list(ui));
                        offset_y = scroll.state.offset.y;
                    });
                },
            );
        }
        assert!(
            offset_y > 0.0,
            "hidden scrollbar must retain wheel scrolling"
        );
    }

    fn collect_leaf_shapes(shape: &egui::Shape, out: &mut Vec<egui::Shape>) {
        match shape {
            egui::Shape::Vec(children) => {
                for child in children {
                    collect_leaf_shapes(child, out);
                }
            }
            leaf => out.push(leaf.clone()),
        }
    }

    fn build_test_app(context: &egui::Context, url: &str) -> YtApp {
        let texture = app_icon_texture(context);
        YtApp {
            icon_texture: texture,
            icon_pixels_per_point: 1.0,
            runtime_dir: PathBuf::new(),
            tool: PathBuf::new(),
            ffmpeg: PathBuf::new(),
            node: PathBuf::new(),
            url: url.to_owned(),
            download_dir: PathBuf::new(),
            quality: Quality::default(),
            version: String::new(),
            tasks: Vec::new(),
            next_task_id: 1,
            custom_dialogs: std::collections::VecDeque::new(),
            form_error: None,
            version_check: None,
            latest_version: None,
            is_current: false,
            check_error: None,
            update_receiver: None,
            update_progress: 0.0,
            update_detail: String::new(),
            update_notice: None,
            toast: None,
            delete_task_id: None,
            login_receiver: None,
            login_task_id: None,
        }
    }

    #[test]
    fn successful_update_restarts_and_closes_the_old_window() {
        let context = egui::Context::default();
        let mut app = build_test_app(&context, "");
        let output = context.run(Default::default(), |ctx| {
            app.restart_after_update(ctx, "2027.01.01".to_owned(), || Ok(()));
        });
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(commands.contains(&egui::ViewportCommand::Close));
        assert_eq!(
            app.update_notice,
            Some(("已更新到 2027.01.01，正在重启…".to_owned(), true))
        );
    }

    #[test]
    fn failed_restart_keeps_the_old_window_open() {
        let context = egui::Context::default();
        let mut app = build_test_app(&context, "");
        let output = context.run(Default::default(), |ctx| {
            app.restart_after_update(ctx, "2027.01.01".to_owned(), || Err("启动失败".to_owned()));
        });
        let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
        assert!(!commands.contains(&egui::ViewportCommand::Close));
        assert_eq!(
            app.update_notice,
            Some((
                "已更新到 2027.01.01，但自动重启失败：启动失败，请手动重新打开程序".to_owned(),
                false
            ))
        );
    }

    fn render_download_form(
        url: &str,
        pointer: Option<egui::Pos2>,
    ) -> (Vec<egui::Shape>, egui::TextureId) {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, url);
        let texture_id = app.icon_texture.id();
        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(560.0, 600.0),
            )),
            ..Default::default()
        };
        if let Some(pos) = pointer {
            raw_input.events.push(egui::Event::PointerMoved(pos));
        }
        let output = context.run(raw_input, |ctx| {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::none()
                        .fill(BACKGROUND)
                        .inner_margin(Margin::symmetric(34.0, 22.0)),
                )
                .show(ctx, |ui| app.download_form(ui));
        });
        let mut shapes = Vec::new();
        for clipped in &output.shapes {
            collect_leaf_shapes(&clipped.shape, &mut shapes);
        }
        (shapes, texture_id)
    }

    fn shape_text_pos(shapes: &[egui::Shape], text: &str) -> (egui::Pos2, Vec2) {
        shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some((t.pos, t.galley.size())),
                _ => None,
            })
            .unwrap_or_else(|| panic!("text not found: {text}"))
    }

    #[test]
    fn first_run_uses_desktop_and_saved_location_is_reloaded() {
        let root = std::env::temp_dir().join(format!(
            "yt-download-location-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let app_dir = root.join("app");
        let desktop = root.join("Desktop");
        let saved = root.join("Videos");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&desktop).unwrap();
        std::fs::create_dir_all(&saved).unwrap();

        assert_eq!(
            resolve_download_dir(&app_dir, None, Some(desktop.clone())),
            desktop
        );
        save_download_dir(&app_dir, &saved).unwrap();
        assert_eq!(load_download_dir(&app_dir), saved);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn save_location_button_is_at_the_right_of_the_quality_row() {
        let (shapes, _) = render_download_form("", None);
        let (quality_pos, quality_size) = shape_text_pos(&shapes, "清晰度");
        let (hd_pos, hd_size) = shape_text_pos(&shapes, "最高1080P");
        let (highest_pos, highest_size) = shape_text_pos(&shapes, "最高");
        let (custom_pos, custom_size) = shape_text_pos(&shapes, "自定义");
        assert!(highest_pos.x > hd_pos.x + hd_size.x);
        assert!(custom_pos.x > highest_pos.x + highest_size.x);
        let (location_pos, location_size) = shape_text_pos(&shapes, "修改保存位置");
        let quality_center = quality_pos.y + quality_size.y / 2.0;
        let location_center = location_pos.y + location_size.y / 2.0;
        assert!(
            (quality_center - location_center).abs() < 6.0,
            "quality center {quality_center} != location center {location_center}"
        );
        assert!(location_pos.x > custom_pos.x + custom_size.x);
        let card_right = shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == SURFACE_SOFT => Some(rect.rect.max.x),
                _ => None,
            })
            .expect("download card rectangle");
        assert!(
            location_pos.x + location_size.x > card_right - 52.0
                && location_pos.x + location_size.x < card_right,
            "save location button is not at the far right: {location_pos:?}"
        );
        let download_rect = shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == RED => Some(rect.rect),
                _ => None,
            })
            .expect("download button rectangle");
        assert!(
            (download_rect.width() - 56.0).abs() < 0.1,
            "download button width was stretched to {}",
            download_rect.width()
        );
        let input_rects: Vec<egui::Rect> = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == INPUT => Some(rect.rect),
                _ => None,
            })
            .collect();
        let location_rect = input_rects
            .iter()
            .find(|rect| {
                (rect.width() - 88.0).abs() < 0.1
            })
            .copied();
        assert!(location_rect.is_some(), "input rects: {input_rects:?}");
        let location_rect = location_rect.unwrap();
        assert!(
            (download_rect.max.x - location_rect.max.x).abs() < 0.1,
            "download right {} != save location right {}",
            download_rect.max.x,
            location_rect.max.x
        );
    }

    #[test]
    fn download_card_layout_and_spacing() {
        let (shapes, texture_id) = render_download_form("", None);
        let card_rect = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == SURFACE_SOFT => Some(rect.rect),
                _ => None,
            })
            .next()
            .expect("download card rectangle");
        let left_margin = card_rect.min.x;
        let right_margin = 560.0 - card_rect.max.x;
        assert!(
            (left_margin - right_margin).abs() < 1.0,
            "left margin {left_margin} != right margin {right_margin}"
        );
        let input_rect = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == INPUT && rect.stroke.color == LINE => {
                    Some(rect.rect)
                }
                _ => None,
            })
            .next()
            .expect("url input rectangle");
        let icon_rect = shapes
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill_texture_id == texture_id => Some(rect.rect),
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture_id => {
                    Some(mesh.calc_bounds())
                }
                _ => None,
            })
            .next()
            .expect("icon image rect");
        let radio_gap = shape_text_pos(&shapes, "自定义").0.x
            - (shape_text_pos(&shapes, "最高1080P").0.x + shape_text_pos(&shapes, "最高1080P").1.x);
        let has_link_title = shapes.iter().any(|shape| {
            matches!(
                shape,
                egui::Shape::Text(text) if text.galley.text() == "视频链接"
            )
        });
        assert!(!has_link_title, "video link label should be removed");
        assert!(
            icon_rect.max.x < input_rect.min.x,
            "icon must sit left of input"
        );
        assert!(
            (icon_rect.height() - input_rect.height()).abs() < 0.5,
            "icon height {} != input height {}",
            icon_rect.height(),
            input_rect.height()
        );
        assert!(
            (icon_rect.center().y - input_rect.center().y).abs() < 0.5,
            "icon center {:?} != input center {:?}",
            icon_rect.center(),
            input_rect.center()
        );
        assert!(
            card_rect.height() <= 145.0,
            "card too tall: {}",
            card_rect.height()
        );
        let has_placeholder = shapes.iter().any(|shape| {
            matches!(
                shape,
                egui::Shape::Text(text) if text.galley.text() == "请填写视频链接"
            )
        });
        assert!(has_placeholder, "placeholder missing");
        let placeholder_color = shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Text(text) if text.galley.text() == "请填写视频链接" => text
                    .galley
                    .job
                    .sections
                    .first()
                    .map(|section| section.format.color),
                _ => None,
            })
            .expect("placeholder color");
        assert_eq!(placeholder_color, MUTED, "placeholder must be gray");
        let (ph_pos, ph_size) = shape_text_pos(&shapes, "请填写视频链接");
        assert!(
            ((ph_pos.y + ph_size.y / 2.0) - input_rect.center().y).abs() < 1.0,
            "placeholder not centered"
        );
        assert!(radio_gap >= 35.0, "radio gap too small: {radio_gap}");
    }

    #[test]
    fn url_text_and_clear_button_are_centered() {
        let url = "https://www.youtube.com/shorts/test";
        let probe = render_download_form(url, None).0;
        let input_rect = probe
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == INPUT && rect.stroke.color == LINE => {
                    Some(rect.rect)
                }
                _ => None,
            })
            .unwrap();
        let (shapes, _) = render_download_form(url, Some(input_rect.center()));
        let input_rect = shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Rect(rect) if rect.fill == INPUT && rect.stroke.color == LINE => {
                    Some(rect.rect)
                }
                _ => None,
            })
            .unwrap();
        let (text_pos, text_size) = shape_text_pos(&shapes, url);
        let (close_pos, close_size) = shape_text_pos(&shapes, "×");
        let text_center_y = text_pos.y + text_size.y / 2.0;
        let close_center_y = close_pos.y + close_size.y / 2.0;
        assert!((text_center_y - input_rect.center().y).abs() < 1.0);
        assert!((close_center_y - input_rect.center().y).abs() < 1.0);
        assert!((close_center_y - text_center_y).abs() < 1.0);
    }

    #[test]
    fn clicking_clear_button_clears_url() {
        let url = "https://www.youtube.com/shorts/test";
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, url);
        let mut run_frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(560.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            context.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(Margin::symmetric(34.0, 22.0)))
                    .show(ctx, |ui| app.download_form(ui));
            })
        };
        let first = run_frame(Vec::new());
        let mut leaf_shapes = Vec::new();
        for clipped in &first.shapes {
            collect_leaf_shapes(&clipped.shape, &mut leaf_shapes);
        }
        let input_rect = leaf_shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == INPUT && r.stroke.color == LINE => Some(r.rect),
                _ => None,
            })
            .unwrap();
        let clear_pos = egui::Pos2::new(input_rect.right() - 20.0, input_rect.center().y);
        run_frame(vec![egui::Event::PointerMoved(clear_pos)]);
        run_frame(vec![egui::Event::PointerButton {
            pos: clear_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        run_frame(vec![egui::Event::PointerButton {
            pos: clear_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(app.url.is_empty(), "clear button did not clear url");
    }

    fn sample_task(id: u64, state: TaskState) -> DownloadTask {
        DownloadTask {
            id,
            url: "https://example.com/v".to_owned(),
            title: "测试视频标题".to_owned(),
            receiver: None,
            cancel: Arc::new(AtomicBool::new(false)),
            texture: None,
            detail: "无法读取视频信息：WARNING test error log".to_owned(),
            last_log: "ERROR log line".to_owned(),
            progress: 0.11,
            state,
            output_file: None,
            output_dir: PathBuf::from("D:/videos"),
            custom: false,
            quality: Quality::Highest1080,
            login_required: false,
            login_attempted: false,
        }
    }

    fn collect_app_shapes(output: &egui::FullOutput) -> Vec<egui::Shape> {
        let mut shapes = Vec::new();
        for clipped in &output.shapes {
            collect_leaf_shapes(&clipped.shape, &mut shapes);
        }
        shapes
    }

    #[test]
    fn long_title_is_truncated_before_status_and_delete_controls() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        let mut task = sample_task(1, TaskState::Probing);
        task.title = "深圳APEC：「AI奇幻之城」背後的兩個世界 - BBC News 中文：超長視頻標題用於驗證省略號與右側控制項不重疊".to_owned();
        app.tasks = vec![task];

        let shapes = run_task_ui(&context, &mut app, 1.0, Vec::new());
        let title = shapes
            .iter()
            .find_map(|shape| match shape {
                egui::Shape::Text(text) if text.galley.text().starts_with("深圳APEC") => {
                    Some(text)
                }
                _ => None,
            })
            .expect("long title shape");
        assert!(
            title.galley.elided,
            "long title was not truncated: {}",
            title.galley.text()
        );
        let title_right = title.pos.x + title.galley.size().x;
        let (tag_pos, _) = shape_text_pos(&shapes, "读取信息");
        let (delete_pos, _) = shape_text_pos(&shapes, "×");
        assert!(
            title_right < tag_pos.x,
            "title right {title_right} overlaps tag at {}",
            tag_pos.x
        );
        assert!(
            title_right < delete_pos.x,
            "title right {title_right} overlaps delete at {}",
            delete_pos.x
        );
    }

    #[test]
    fn task_cards_are_compact_without_header_or_bar_text_overlap() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        let mut downloading = sample_task(2, TaskState::Downloading);
        downloading.progress = 0.423;
        app.tasks = vec![sample_task(1, TaskState::Failed), downloading];
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(560.0, 430.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(Margin::symmetric(34.0, 22.0)))
                    .show(ctx, |ui| app.task_list(ui));
            },
        );
        let shapes = collect_app_shapes(&output);
        let has_clear = shapes
            .iter()
            .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "清除已结束"));
        let has_task_header = shapes
            .iter()
            .any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text().starts_with("下载任务")));
        assert!(!has_clear, "clear finished button should be removed");
        assert!(!has_task_header, "task header should be removed");
        let failed_card = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r) if r.fill == RED_SOFT => Some(r.rect),
                _ => None,
            })
            .expect("failed card rect");
        assert!(
            failed_card.height() <= 75.0,
            "failed card height too large: {}",
            failed_card.height()
        );
        assert!(shapes.iter().all(|s| !matches!(s, egui::Shape::Text(t) if failed_card.contains(t.pos) && t.galley.text().contains('%'))), "failed card still shows progress text");
        let bar_rect = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Rect(r)
                    if r.rect.height() >= 3.0
                        && r.rect.height() <= 6.5
                        && r.rect.width() > 80.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .next()
            .expect("progress bar rect");
        let overlapping_text: Vec<String> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t)
                    if bar_rect.contains(egui::Pos2::new(
                        t.pos.x + t.galley.size().x / 2.0,
                        t.pos.y + t.galley.size().y / 2.0,
                    )) =>
                {
                    Some(t.galley.text().to_owned())
                }
                _ => None,
            })
            .collect();
        assert!(
            overlapping_text.is_empty(),
            "text overlaps progress bar: {overlapping_text:?}"
        );
    }

    fn run_task_ui(
        context: &egui::Context,
        app: &mut YtApp,
        time: f64,
        events: Vec<egui::Event>,
    ) -> Vec<egui::Shape> {
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(560.0, 430.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(Margin::symmetric(34.0, 22.0)))
                    .show(ctx, |ui| app.task_list(ui));
                app.delete_confirm_dialog(ctx);
                app.toast_overlay(ctx);
            },
        );
        collect_app_shapes(&output)
    }

    fn click_in_task_ui(context: &egui::Context, app: &mut YtApp, time: f64, pos: egui::Pos2) {
        run_task_ui(context, app, time, vec![egui::Event::PointerMoved(pos)]);
        run_task_ui(
            context,
            app,
            time,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_task_ui(
            context,
            app,
            time,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    #[test]
    fn clicking_error_copies_and_shows_bottom_right_toast_for_two_seconds() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        app.tasks = vec![sample_task(1, TaskState::Failed)];
        let shapes = run_task_ui(&context, &mut app, 1.0, Vec::new());
        let (detail_pos, detail_size) = shape_text_pos(&shapes, &app.tasks[0].detail);
        click_in_task_ui(
            &context,
            &mut app,
            1.0,
            egui::Pos2::new(
                detail_pos.x + detail_size.x / 2.0,
                detail_pos.y + detail_size.y / 2.0,
            ),
        );
        let shapes = run_task_ui(&context, &mut app, 2.9, Vec::new());
        let (toast_pos, toast_size) = shape_text_pos(&shapes, "已复制到剪切板");
        assert!(
            toast_pos.x > 380.0 && toast_pos.y > 300.0,
            "toast not bottom-right: {toast_pos:?}"
        );
        assert!(toast_pos.y + toast_size.y < 430.0);
        let shapes = run_task_ui(&context, &mut app, 3.05, Vec::new());
        assert!(shapes
            .iter()
            .all(|s| !matches!(s, egui::Shape::Text(t) if t.galley.text() == "已复制到剪切板")));
        assert!(app.toast.is_none());
    }

    #[test]
    fn close_button_confirms_before_removing_card() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        app.tasks = vec![
            sample_task(1, TaskState::Failed),
            sample_task(2, TaskState::Complete),
        ];
        let shapes = run_task_ui(&context, &mut app, 1.0, Vec::new());
        let (close_pos, close_size) = shape_text_pos(&shapes, "×");
        click_in_task_ui(
            &context,
            &mut app,
            1.0,
            egui::Pos2::new(
                close_pos.x + close_size.x / 2.0,
                close_pos.y + close_size.y / 2.0,
            ),
        );
        assert_eq!(app.delete_task_id, Some(1));
        assert_eq!(app.tasks.len(), 2);
        let shapes = run_task_ui(&context, &mut app, 1.1, Vec::new());
        let (cancel_pos, cancel_size) = shape_text_pos(&shapes, "取消");
        click_in_task_ui(
            &context,
            &mut app,
            1.2,
            egui::Pos2::new(
                cancel_pos.x + cancel_size.x / 2.0,
                cancel_pos.y + cancel_size.y / 2.0,
            ),
        );
        assert!(app.delete_task_id.is_none());
        assert_eq!(app.tasks.len(), 2);

        app.delete_task_id = Some(1);
        let shapes = run_task_ui(&context, &mut app, 1.3, Vec::new());
        let (confirm_pos, confirm_size) = shape_text_pos(&shapes, "确认删除");
        click_in_task_ui(
            &context,
            &mut app,
            1.4,
            egui::Pos2::new(
                confirm_pos.x + confirm_size.x / 2.0,
                confirm_pos.y + confirm_size.y / 2.0,
            ),
        );
        assert!(app.delete_task_id.is_none());
        assert_eq!(app.tasks.len(), 1);
        assert_eq!(app.tasks[0].id, 2);
    }

    #[test]
    fn removing_task_keeps_local_file_and_cancels_active_work() {
        let context = egui::Context::default();
        let mut app = build_test_app(&context, "");
        let temp_file =
            std::env::temp_dir().join(format!("yt-remove-test-{}.mp4", std::process::id()));
        std::fs::write(&temp_file, b"keep local video").unwrap();

        let mut finished = sample_task(1, TaskState::Complete);
        finished.output_file = Some(temp_file.clone());
        let mut active = sample_task(2, TaskState::Downloading);
        let (_tx, rx) = std::sync::mpsc::channel();
        active.receiver = Some(rx);
        let active_cancel = Arc::clone(&active.cancel);
        app.tasks = vec![finished, active];

        app.remove_task(1);
        assert!(app.tasks.iter().all(|t| t.id != 1));
        assert!(temp_file.exists(), "local video file must not be deleted");

        app.remove_task(2);
        assert!(app.tasks.is_empty());
        assert!(
            active_cancel.load(Ordering::Relaxed),
            "active task should be cancelled"
        );

        std::fs::remove_file(&temp_file).unwrap();
    }

    #[test]
    fn probing_card_shows_spinner_and_compact_gray_cancel() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        let mut probing = sample_task(9, TaskState::Probing);
        probing.detail = "正在分析标题、封面与可用画质".to_owned();
        let cancel_flag = Arc::clone(&probing.cancel);
        app.tasks = vec![probing];
        let mut run_frame = |events: Vec<egui::Event>| {
            let output = context.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::new(560.0, 430.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::none().inner_margin(Margin::symmetric(34.0, 22.0)))
                        .show(ctx, |ui| app.task_list(ui));
                },
            );
            collect_app_shapes(&output)
        };
        let shapes = run_frame(Vec::new());
        let has_unwanted_text = shapes.iter().any(|s| {
            matches!(s, egui::Shape::Text(t)
            if t.galley.text().contains("正在分析") || t.galley.text().contains("正在获取"))
        });
        assert!(
            !has_unwanted_text,
            "probing body should not show 正在 texts"
        );
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Path(p) if p.stroke.width >= 2.0 && p.points.len() >= 20)), "spinner arc missing");
        let cancel_rect = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Rect(r)
                    if r.fill == MUTED && r.rect.width() <= 64.0 && r.rect.height() <= 30.0 =>
                {
                    Some(r.rect)
                }
                _ => None,
            })
            .expect("compact gray cancel button");
        let pos = cancel_rect.center();
        run_frame(vec![egui::Event::PointerMoved(pos)]);
        run_frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }]);
        run_frame(vec![egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(
            cancel_flag.load(Ordering::Relaxed),
            "cancel click did not set flag"
        );
    }

    fn run_custom_dialog(
        context: &egui::Context,
        app: &mut YtApp,
        events: Vec<egui::Event>,
    ) -> Vec<egui::Shape> {
        let out = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(560.0, 520.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| app.custom_quality_dialog(ctx),
        );
        collect_app_shapes(&out)
    }

    fn click_custom_dialog(context: &egui::Context, app: &mut YtApp, pos: egui::Pos2) {
        run_custom_dialog(context, app, vec![egui::Event::PointerMoved(pos)]);
        run_custom_dialog(
            context,
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_custom_dialog(
            context,
            app,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    #[test]
    fn custom_quality_dialog_has_cover_aligned_columns_and_bottom_right_buttons() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(32, 18)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let tex = load_thumbnail(&context, 42, png.get_ref()).unwrap();
        let tex_id = tex.id();
        let mut task = sample_task(42, TaskState::AwaitingSelection);
        task.texture = Some(tex);
        app.tasks = vec![task];
        let make_opt = |height: u32| ResolutionOption {
            height,
            format_id: height.to_string(),
            size: Some(10_000_000),
            approximate: true,
        };
        app.custom_dialogs.push_back(CustomDialog {
            task_id: 42,
            title: "封面测试视频标题".to_owned(),
            options: vec![make_opt(1080), make_opt(720)],
            selected: Some(1080),
        });
        for _ in 0..6 {
            run_custom_dialog(&context, &mut app, Vec::new());
        }
        let shapes = run_custom_dialog(&context, &mut app, Vec::new());
        let cover_rect = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Mesh(m) if m.texture_id == tex_id => Some(m.calc_bounds()),
                _ => None,
            })
            .next()
            .expect("cover image in dialog");
        let (title_pos, _) = shape_text_pos(&shapes, "封面测试视频标题");
        assert!(
            title_pos.x > cover_rect.max.x && title_pos.y < cover_rect.bottom(),
            "title should sit right of cover: {title_pos:?} vs {cover_rect:?}"
        );

        let (q_head_pos, q_head_size) = shape_text_pos(&shapes, "画质");
        let (s_head_pos, s_head_size) = shape_text_pos(&shapes, "大小");
        let (opt_pos, _opt_size) = shape_text_pos(&shapes, "1080P");
        let size_entry = shapes
            .iter()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text().contains("MB") => {
                    Some((t.pos, t.galley.size()))
                }
                _ => None,
            })
            .expect("size column value");
        assert!(
            s_head_pos.x > q_head_pos.x + q_head_size.x,
            "size column must be to the right"
        );
        assert!(s_head_pos.y < opt_pos.y);
        let size_right = size_entry.0.x + size_entry.1.x;
        assert!(
            (size_right - (s_head_pos.x + s_head_size.x)).abs() < 2.0,
            "size values should right-align with header: {size_right} vs {}",
            s_head_pos.x + s_head_size.x
        );
        assert!(
            (opt_pos.y - size_entry.0.y).abs() < 2.0,
            "quality and size on same row"
        );

        let (cancel_pos, cancel_size) = shape_text_pos(&shapes, "取消");
        let (confirm_pos, _confirm_size) = shape_text_pos(&shapes, "确认下载");
        assert!(
            (cancel_pos.y - confirm_pos.y).abs() < 1.0,
            "buttons not on same row"
        );
        assert!(
            cancel_pos.x + cancel_size.x < confirm_pos.x,
            "buttons overlap or wrong order"
        );
        assert!(
            cancel_pos.x > 280.0,
            "buttons should be on bottom-right side"
        );

        let (p720_pos, p720_size) = shape_text_pos(&shapes, "720P");
        click_custom_dialog(
            &context,
            &mut app,
            egui::Pos2::new(
                p720_pos.x + p720_size.x / 2.0,
                p720_pos.y + p720_size.y / 2.0,
            ),
        );
        assert_eq!(
            app.custom_dialogs.front().map(|d| d.selected),
            Some(Some(720))
        );

        let shapes = run_custom_dialog(&context, &mut app, Vec::new());
        let (cpos, csize) = shape_text_pos(&shapes, "取消");
        click_custom_dialog(
            &context,
            &mut app,
            egui::Pos2::new(cpos.x + csize.x / 2.0, cpos.y + csize.y / 2.0),
        );
        assert!(app.custom_dialogs.is_empty(), "cancel should close dialog");
        assert!(app.tasks[0].state == TaskState::Cancelled);
    }

    #[test]
    fn completed_card_hides_detail_saved_label_and_open_folder_button() {
        let context = egui::Context::default();
        configure_style(&context);
        context.set_pixels_per_point(1.0);
        let mut app = build_test_app(&context, "");
        let mut completed = sample_task(5, TaskState::Complete);
        completed.title = "标题正常保留".to_owned();
        completed.detail = "文件名详情需要隐藏.mp4".to_owned();
        completed.progress = 1.0;
        app.tasks = vec![completed];
        let output = context.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(560.0, 430.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().inner_margin(Margin::symmetric(34.0, 22.0)))
                    .show(ctx, |ui| app.task_list(ui));
            },
        );
        let shapes = collect_app_shapes(&output);
        assert!(shapes.iter().all(|s| !matches!(s, egui::Shape::Text(t) if t.galley.text().contains("文件名详情需要隐藏"))));
        assert!(shapes.iter().all(|s| !matches!(s, egui::Shape::Text(t) if t.galley.text() == "MP4 已保存")));
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "标题正常保留")));
        assert!(shapes.iter().all(|s| !matches!(s, egui::Shape::Text(t) if t.galley.text() == "打开文件夹")));
    }

    #[test]
    fn multilingual_font_fallbacks_are_registered_after_primary_font() {
        let mut fonts = FontDefinitions::default();
        apply_multilingual_fonts(&mut fonts);
        for key in SCRIPT_FALLBACK_FONTS.iter().map(|(name, _)| *name) {
            assert!(fonts.font_data.contains_key(key), "font data missing for {key}");
        }
        let prop = fonts.families.get(&FontFamily::Proportional).unwrap();
        assert_eq!(prop.first().map(String::as_str), Some("yahei"));
        for key in SCRIPT_FALLBACK_FONTS.iter().map(|(name, _)| *name) {
            assert!(prop.iter().any(|f| f == key), "proportional missing {key}");
        }
        let mono = fonts.families.get(&FontFamily::Monospace).unwrap();
        for key in SCRIPT_FALLBACK_FONTS.iter().map(|(name, _)| *name) {
            assert!(mono.iter().any(|f| f == key), "monospace missing {key}");
        }
        let display = fonts.families.get(&display_family()).unwrap();
        for key in SCRIPT_FALLBACK_FONTS.iter().map(|(name, _)| *name) {
            assert!(display.iter().any(|f| f == key), "display missing {key}");
        }
    }

    #[test]
    fn thumbnail_bytes_become_an_egui_texture() {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(16, 9)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        let context = egui::Context::default();
        assert!(load_thumbnail(&context, 7, bytes.get_ref()).is_some());
    }
}
