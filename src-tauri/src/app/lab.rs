//! The PDF Lab: tools for whole files (merge, split, compress, …), the way
//! online PDF sites offer them, but run on this computer (see `crate::lab`).
//! The tools sit on a page of their own beside the library; each writes new
//! files and leaves the ones it was given as they were.

use super::*;
use crate::lab::{Job, Paper, Spot};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tool {
    Merge,
    Split,
    Organize,
    Extract,
    Remove,
    Rotate,
    ToImages,
    FromImages,
    Office,
    Text,
    Numbers,
    Watermark,
    Crop,
    Compress,
    Unlock,
    Repair,
}

/// What a tool takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Takes {
    Pdf,
    Pictures,
    Office,
}

const PICTURES: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"];
const OFFICE: &[&str] = &["doc", "docx", "odt", "rtf", "xls", "xlsx", "ods", "ppt", "pptx", "odp"];

impl Tool {
    pub(super) fn name(self) -> &'static str {
        tr(match self {
            Tool::Merge => "Merge",
            Tool::Split => "Split",
            Tool::Organize => "Organize pages",
            Tool::Extract => "Extract pages",
            Tool::Remove => "Remove pages",
            Tool::Rotate => "Rotate",
            Tool::ToImages => "PDF to pictures",
            Tool::FromImages => "Pictures to PDF",
            Tool::Office => "Office to PDF",
            Tool::Text => "PDF to text",
            Tool::Numbers => "Page numbers",
            Tool::Watermark => "Watermark",
            Tool::Crop => "Crop",
            Tool::Compress => "Compress",
            Tool::Unlock => "Unlock",
            Tool::Repair => "Repair",
        })
    }

    pub(super) fn blurb(self) -> &'static str {
        tr(match self {
            Tool::Merge => "Several documents into one",
            Tool::Split => "One document into several",
            Tool::Organize => "Reorder and turn pages",
            Tool::Extract => "Only the pages you choose",
            Tool::Remove => "A copy without some pages",
            Tool::Rotate => "Turn pages the right way",
            Tool::ToImages => "Each page as PNG or JPG",
            Tool::FromImages => "JPG or PNG into a PDF",
            Tool::Office => "Word, Excel and PowerPoint",
            Tool::Text => "The text, as a plain file",
            Tool::Numbers => "Numbers at the foot or top",
            Tool::Watermark => "Text across every page",
            Tool::Crop => "Trim the page margins",
            Tool::Compress => "Smaller file, lighter pictures",
            Tool::Unlock => "A copy without the password",
            Tool::Repair => "Mend a damaged file",
        })
    }

    pub(super) fn icon(self) -> Icon {
        match self {
            Tool::Merge => Icon::Merge,
            Tool::Split => Icon::Split,
            Tool::Organize => Icon::Grid,
            Tool::Extract => Icon::PageOut,
            Tool::Remove => Icon::PageMinus,
            Tool::Rotate => Icon::RotateRight,
            Tool::ToImages => Icon::Image,
            Tool::FromImages => Icon::Images,
            Tool::Office => Icon::Slides,
            Tool::Text => Icon::File,
            Tool::Numbers => Icon::Hash,
            Tool::Watermark => Icon::Stamp,
            Tool::Crop => Icon::Crop,
            Tool::Compress => Icon::Minimize,
            Tool::Unlock => Icon::Unlock,
            Tool::Repair => Icon::Wrench,
        }
    }

    fn takes(self) -> Takes {
        match self {
            Tool::FromImages => Takes::Pictures,
            Tool::Office => Takes::Office,
            _ => Takes::Pdf,
        }
    }

    /// Takes several files (in an order that matters).
    fn many(self) -> bool {
        matches!(self, Tool::Merge | Tool::FromImages | Tool::Office)
    }

    /// The word added to a new file's name.
    fn suffix(self) -> &'static str {
        tr(match self {
            Tool::Merge => "merged",
            Tool::Organize => "organized",
            Tool::Extract => "extract",
            Tool::Remove => "edited",
            Tool::Rotate => "rotated",
            Tool::Numbers => "numbered",
            Tool::Watermark => "watermarked",
            Tool::Crop => "cropped",
            Tool::Compress => "compressed",
            Tool::Unlock => "unlocked",
            Tool::Repair => "repaired",
            _ => "new",
        })
    }
}

/// The tools, by what they're for.
pub(super) fn groups() -> [(&'static str, &'static [Tool]); 4] {
    [
        (tr("Organize"), &[Tool::Merge, Tool::Split, Tool::Organize, Tool::Extract, Tool::Remove, Tool::Rotate]),
        (tr("Convert"), &[Tool::ToImages, Tool::FromImages, Tool::Office, Tool::Text]),
        (tr("Edit"), &[Tool::Numbers, Tool::Watermark, Tool::Crop]),
        (tr("Optimize"), &[Tool::Compress, Tool::Unlock, Tool::Repair]),
    ]
}

pub(super) struct LabFile {
    path: String,
    name: String,
    size: u64,
    pages: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SplitBy {
    EachPage,
    Every,
    Ranges,
}

/// The state of the Lab page.
pub(super) struct Lab {
    pub(super) tool: Option<Tool>,
    files: Vec<LabFile>,
    split_by: SplitBy,
    every: u32,
    ranges: String,
    turn: u8,
    dpi: usize,
    jpeg: bool,
    paper: usize,
    margin: usize,
    spot: usize,
    start: u32,
    from: u32,
    num_size: usize,
    mark: String,
    opacity: f32,
    diagonal: bool,
    level: usize,
    crop_mm: f32,
    password: String,
    /// The job under way: its id and how far along.
    running: Option<(u64, f32)>,
    next_id: u64,
    result: Option<Result<crate::lab::Done, String>>,
    /// Organize: the pages in their new order, each with its extra turn.
    order: Vec<(u32, u8)>,
    picked: HashSet<usize>,
    thumbs: HashMap<u32, egui::TextureHandle>,
    asked: HashSet<u32>,
    /// LibreOffice, looked for once.
    office: Option<Option<PathBuf>>,
    office_job: Option<Arc<Mutex<Option<Result<crate::lab::Done, String>>>>>,
    library_pick: String,
}

impl Default for Lab {
    fn default() -> Self {
        Lab {
            tool: None,
            files: Vec::new(),
            split_by: SplitBy::EachPage,
            every: 2,
            ranges: String::new(),
            turn: 1,
            dpi: 1,
            jpeg: true,
            paper: 0,
            margin: 1,
            spot: 0,
            start: 1,
            from: 1,
            num_size: 1,
            mark: String::new(),
            opacity: 0.3,
            diagonal: true,
            level: 1,
            crop_mm: 10.0,
            password: String::new(),
            running: None,
            next_id: 1,
            result: None,
            order: Vec::new(),
            picked: HashSet::new(),
            thumbs: HashMap::new(),
            asked: HashSet::new(),
            office: None,
            office_job: None,
            library_pick: String::new(),
        }
    }
}

impl Lab {
    pub(super) fn open_tool(&mut self, t: Tool) {
        let keep = self.tool.is_some_and(|old| old.takes() == t.takes());
        self.tool = Some(t);
        self.result = None;
        if !keep {
            self.files.clear();
        }
        if !t.many() {
            self.files.truncate(1);
        }
        self.reset_pages();
    }

    fn reset_pages(&mut self) {
        self.order.clear();
        self.picked.clear();
        self.thumbs.clear();
        self.asked.clear();
    }

    fn first(&self) -> Option<&LabFile> {
        self.files.first()
    }
}

/// What the page asked for this frame.
enum Act {
    Home,
    Leave,
    Tool(Tool),
    Pick,
    FromLibrary(String),
    Drop(usize),
    Move(usize, i32),
    Run,
    Again,
    Open(PathBuf),
    Reveal(PathBuf),
    ToLibrary(Vec<PathBuf>),
}

impl Folio {
    /// Files dropped on the window or chosen: the open tool takes them.
    pub(super) fn lab_add_files(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let Some(tool) = self.lab.tool else {
            self.notify(ctx, ToastKind::Info, tr("Choose a tool first"), None);
            return;
        };
        let fits = |p: &PathBuf| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            match tool.takes() {
                Takes::Pdf => ext == "pdf",
                Takes::Pictures => PICTURES.contains(&ext.as_str()),
                Takes::Office => OFFICE.contains(&ext.as_str()),
            }
        };
        let (ok, skipped): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(fits);
        if !skipped.is_empty() {
            let what = match tool.takes() {
                Takes::Pdf => tr("PDF files"),
                Takes::Pictures => tr("pictures"),
                Takes::Office => tr("office documents"),
            };
            self.notify(ctx, ToastKind::Info, &trf!("{tool} takes {what}", tool = tool.name(), what = what), Some(skipped.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect::<Vec<_>>().join(", ")));
        }
        if ok.is_empty() {
            return;
        }
        if !tool.many() {
            self.lab.files.clear();
            self.lab.reset_pages();
        }
        for p in ok {
            let path = p.to_string_lossy().into_owned();
            if self.lab.files.iter().any(|f| f.path == path) {
                continue;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if tool.takes() == Takes::Pdf {
                self.worker.send(Req::LabInfo { path: path.clone() });
            }
            self.lab.files.push(LabFile { path, name, size, pages: None });
            if !tool.many() {
                break;
            }
        }
        self.lab.result = None;
    }

    /// What the PDF thread sent back for the Lab.
    pub(super) fn lab_res(&mut self, ctx: &egui::Context, res: Res) {
        match res {
            Res::LabProgress { id, done } => {
                if let Some((rid, d)) = &mut self.lab.running {
                    if *rid == id {
                        *d = done;
                    }
                }
            }
            Res::LabDone { id, result } => {
                if self.lab.running.is_some_and(|(rid, _)| rid == id) {
                    self.lab.running = None;
                    if let Err(e) = &result {
                        self.notify(ctx, ToastKind::Error, tr("The tool stopped"), Some(e.clone()));
                    }
                    self.lab.result = Some(result);
                }
            }
            Res::LabInfo { path, pages } => {
                if let Some(f) = self.lab.files.iter_mut().find(|f| f.path == path) {
                    f.pages = pages;
                }
                if self.lab.tool == Some(Tool::Organize) && self.lab.first().is_some_and(|f| f.path == path) && self.lab.order.is_empty() {
                    self.lab.order = (0..pages.unwrap_or(0)).map(|p| (p, 0)).collect();
                }
            }
            Res::LabThumb { path, page, img } => {
                if self.lab.first().is_some_and(|f| f.path == path) {
                    let tex = ctx.load_texture(format!("lab-{page}"), img, egui::TextureOptions::LINEAR);
                    self.lab.thumbs.insert(page, tex);
                }
            }
            _ => {}
        }
    }

    /// The new file's path for `tool` on `input`.
    fn lab_out(&self, tool: Tool, input: &str, ext: &str) -> PathBuf {
        let src = std::path::Path::new(input);
        let dir = src.parent().map(|p| p.to_path_buf()).unwrap_or_else(platform::storage_root);
        let stem = crate::lab::stem(input);
        let name = if ext == "pdf" && tool != Tool::FromImages && tool != Tool::Office { format!("{stem} ({}).{ext}", tool.suffix()) } else { format!("{stem}.{ext}") };
        crate::lab::unique(&dir.join(name))
    }

    /// The folder for a tool that makes several files.
    fn lab_dir(&self, input: &str, what: &str) -> PathBuf {
        let src = std::path::Path::new(input);
        let parent = src.parent().map(|p| p.to_path_buf()).unwrap_or_else(platform::storage_root);
        crate::lab::unique(&parent.join(format!("{} ({what})", crate::lab::stem(input))))
    }

    /// The job the page describes, or why it can't run yet.
    fn lab_job(&self) -> Result<Job, String> {
        let l = &self.lab;
        let tool = l.tool.ok_or_else(|| tr("Choose a tool first").to_string())?;
        let Some(first) = l.first() else { return Err(tr("Add a file first").to_string()) };
        let input = first.path.clone();
        let count = first.pages.unwrap_or(0);
        let pages = |s: &str| crate::lab::parse_pages(s, count);
        Ok(match tool {
            Tool::Merge => {
                if l.files.len() < 2 {
                    return Err(tr("Add at least two documents").to_string());
                }
                Job::Merge { inputs: l.files.iter().map(|f| f.path.clone()).collect(), out: self.lab_out(tool, &input, "pdf") }
            }
            Tool::Split => {
                let ranges: Vec<(u32, u32)> = match l.split_by {
                    SplitBy::EachPage => (1..=count).map(|p| (p, p)).collect(),
                    SplitBy::Every => {
                        let n = l.every.max(1);
                        (0..count.div_ceil(n)).map(|k| (k * n + 1, ((k + 1) * n).min(count))).collect()
                    }
                    SplitBy::Ranges => {
                        let mut out = Vec::new();
                        for part in l.ranges.split([',', ';']).map(str::trim).filter(|p| !p.is_empty()) {
                            let p = pages(part)?;
                            if let (Some(&a), Some(&b)) = (p.first(), p.last()) {
                                out.push((a.min(b) + 1, a.max(b) + 1));
                            }
                        }
                        out
                    }
                };
                if ranges.is_empty() {
                    return Err(tr("Say which pages go in each file").to_string());
                }
                let dir = self.lab_dir(&input, tr("split"));
                Job::Split { input, ranges, dir }
            }
            Tool::Organize => {
                if l.order.is_empty() {
                    return Err(tr("No pages are left to save.").to_string());
                }
                Job::Pages { out: self.lab_out(tool, &input, "pdf"), input, pages: l.order.clone() }
            }
            Tool::Extract | Tool::Remove => {
                let chosen = pages(&l.ranges)?;
                if chosen.is_empty() {
                    return Err(tr("Say which pages").to_string());
                }
                let list: Vec<(u32, u8)> = if tool == Tool::Extract {
                    chosen.into_iter().map(|p| (p, 0)).collect()
                } else {
                    let gone: HashSet<u32> = chosen.into_iter().collect();
                    (0..count).filter(|p| !gone.contains(p)).map(|p| (p, 0)).collect()
                };
                Job::Pages { out: self.lab_out(tool, &input, "pdf"), input, pages: list }
            }
            Tool::Rotate => {
                let only: Option<HashSet<u32>> = if l.ranges.trim().is_empty() { None } else { Some(pages(&l.ranges)?.into_iter().collect()) };
                let list = (0..count).map(|p| (p, if only.as_ref().is_none_or(|o| o.contains(&p)) { l.turn } else { 0 })).collect();
                Job::Pages { out: self.lab_out(tool, &input, "pdf"), input, pages: list }
            }
            Tool::ToImages => {
                let only = if l.ranges.trim().is_empty() { None } else { Some(pages(&l.ranges)?) };
                let dir = self.lab_dir(&input, tr("pictures"));
                Job::ToImages { input, pages: only, dpi: [72.0, 150.0, 300.0][l.dpi.min(2)], jpeg: l.jpeg, dir }
            }
            Tool::FromImages => Job::FromImages {
                inputs: l.files.iter().map(|f| f.path.clone()).collect(),
                paper: [Paper::Fit, Paper::A4, Paper::Letter][l.paper.min(2)],
                margin: [0.0, 24.0, 48.0][l.margin.min(2)],
                out: self.lab_out(tool, &input, "pdf"),
            },
            Tool::Office => return Err(String::new()),
            Tool::Text => Job::Text { out: self.lab_out(tool, &input, "txt"), input },
            Tool::Numbers => Job::Numbers {
                out: self.lab_out(tool, &input, "pdf"),
                input,
                spot: [Spot::BottomCenter, Spot::BottomRight, Spot::BottomLeft, Spot::TopCenter, Spot::TopRight][l.spot.min(4)],
                start: l.start.max(1),
                from: l.from.max(1),
                size: [9.0, 11.0, 14.0][l.num_size.min(2)],
            },
            Tool::Watermark => {
                // Left empty, the mark says what the box suggests.
                let text = if l.mark.trim().is_empty() { tr("CONFIDENTIAL").to_string() } else { l.mark.trim().to_string() };
                Job::Watermark { out: self.lab_out(tool, &input, "pdf"), input, text, size: 64.0, opacity: l.opacity, diagonal: l.diagonal }
            }
            Tool::Crop => {
                let m = l.crop_mm.max(0.0) * 72.0 / 25.4;
                Job::Crop { out: self.lab_out(tool, &input, "pdf"), input, margins: [m; 4] }
            }
            Tool::Compress => {
                let (dpi, quality) = [(200.0, 85), (144.0, 72), (96.0, 55)][l.level.min(2)];
                Job::Compress { out: self.lab_out(tool, &input, "pdf"), input, dpi, quality }
            }
            Tool::Unlock => Job::Unlock { out: self.lab_out(tool, &input, "pdf"), input, password: l.password.clone() },
            Tool::Repair => Job::Repair { out: self.lab_out(tool, &input, "pdf"), input },
        })
    }

    fn lab_run(&mut self, ctx: &egui::Context) {
        if self.lab.tool == Some(Tool::Office) {
            let Some(Some(soffice)) = self.lab.office.clone() else { return };
            let files: Vec<String> = self.lab.files.iter().map(|f| f.path.clone()).collect();
            // Where the new PDFs go (next to the documents where there's no
            // dialog to ask with).
            let mut dir: Option<PathBuf> = None;
            if !platform::builtin_picker() {
                #[cfg(not(target_os = "android"))]
                {
                    let start = files.first().and_then(|f| std::path::Path::new(f).parent().map(|p| p.to_path_buf()));
                    let mut d = rfd::FileDialog::new().set_title(tr("Where should the new files go?"));
                    if let Some(s) = start {
                        d = d.set_directory(s);
                    }
                    match d.pick_folder() {
                        Some(f) => dir = Some(f),
                        None => return,
                    }
                }
            }
            let slot = Arc::new(Mutex::new(None));
            self.lab.office_job = Some(slot.clone());
            self.lab.running = Some((0, 0.0));
            self.lab.result = None;
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let mut made = Vec::new();
                let mut fail = None;
                for f in &files {
                    let d = dir.clone().or_else(|| std::path::Path::new(f).parent().map(|p| p.to_path_buf())).unwrap_or_default();
                    match crate::lab::office_to_pdf(&soffice, f, &d) {
                        Ok(p) => made.push(p),
                        Err(e) => fail = Some(e),
                    }
                }
                let r = match (made.is_empty(), fail) {
                    (true, Some(e)) => Err(e),
                    (_, e) => Ok(crate::lab::Done { files: made, note: e }),
                };
                *slot.lock().unwrap() = Some(r);
                ctx2.request_repaint();
            });
            return;
        }
        match self.lab_job() {
            Ok(mut job) => {
                if !platform::builtin_picker() && !ask_where(&mut job) {
                    return;
                }
                let id = self.lab.next_id;
                self.lab.next_id += 1;
                self.lab.running = Some((id, 0.0));
                self.lab.result = None;
                self.worker.send(Req::Lab { id, job });
            }
            Err(e) if !e.is_empty() => self.notify(ctx, ToastKind::Info, &e, None),
            Err(_) => {}
        }
    }

    /// The Lab page.
    pub(super) fn ui_lab(&mut self, ctx: &egui::Context) {
        let pal = self.pal;
        // A LibreOffice conversion running on its own thread.
        if let Some(slot) = &self.lab.office_job {
            let got = slot.lock().ok().and_then(|mut s| s.take());
            if let Some(r) = got {
                self.lab.office_job = None;
                self.lab.running = None;
                self.lab.result = Some(r);
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
        }
        if self.lab.tool == Some(Tool::Office) && self.lab.office.is_none() {
            self.lab.office = Some(crate::lab::office());
        }
        let mut acts: Vec<Act> = Vec::new();
        let mobile = self.mobile;
        // Back (Escape) leaves a tool, then the Lab (on a phone, where there
        // is no title bar to switch from).
        if !self.modal_open() && self.lab.running.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.lab.tool.is_some() {
                acts.push(Act::Home);
            } else if mobile {
                self.view = View::Library;
            }
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let full = ui.available_width();
                let w = full.min(if self.lab.tool.is_some() { 760.0 } else { 980.0 }) - if mobile { 24.0 } else { 48.0 };
                ui.add_space(if mobile { 14.0 } else { 28.0 });
                ui.horizontal(|ui| {
                    ui.add_space(((full - w) / 2.0).max(0.0));
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        match self.lab.tool {
                            None => self.lab_home(ui, &pal, w, &mut acts),
                            Some(t) => self.lab_tool(ui, &pal, t, w, &mut acts),
                        }
                        ui.add_space(40.0);
                    });
                });
            });
        });
        for a in acts {
            match a {
                Act::Leave => self.view = View::Library,
                Act::Home => {
                    self.lab.tool = None;
                    self.lab.result = None;
                }
                Act::Tool(t) => {
                    self.lab.open_tool(t);
                    // A file brought along that this tool can take: count its
                    // pages again (Organize lays them out).
                    if let Some(f) = self.lab.first() {
                        if t.takes() == Takes::Pdf {
                            self.worker.send(Req::LabInfo { path: f.path.clone() });
                        }
                    }
                }
                Act::Pick => {
                    let Some(t) = self.lab.tool else { continue };
                    if platform::builtin_picker() {
                        let exts = match t.takes() {
                            Takes::Pdf => &["pdf"][..],
                            Takes::Pictures => PICTURES,
                            Takes::Office => OFFICE,
                        };
                        self.browser = Some(super::browser::FileBrowser::new(super::browser::PickFor::Lab { exts, many: t.many() }));
                        continue;
                    }
                    #[cfg(not(target_os = "android"))]
                    {
                        let (kind, exts) = match t.takes() {
                            Takes::Pdf => ("PDF", &["pdf"][..]),
                            Takes::Pictures => (tr("Pictures"), PICTURES),
                            Takes::Office => (tr("Office documents"), OFFICE),
                        };
                        // Some systems match extensions case by case.
                        let both: Vec<String> = exts.iter().flat_map(|e| [e.to_string(), e.to_uppercase()]).collect();
                        let d = rfd::FileDialog::new().add_filter(kind, &both);
                        let got = if t.many() { d.pick_files() } else { d.pick_file().map(|f| vec![f]) };
                        if let Some(files) = got {
                            self.lab_add_files(ctx, files);
                        }
                    }
                }
                Act::FromLibrary(path) => self.lab_add_files(ctx, vec![PathBuf::from(path)]),
                Act::Drop(i) => {
                    if i < self.lab.files.len() {
                        self.lab.files.remove(i);
                        if i == 0 {
                            self.lab.reset_pages();
                        }
                        self.lab.result = None;
                    }
                }
                Act::Move(i, d) => {
                    let j = i as i32 + d;
                    if j >= 0 && (j as usize) < self.lab.files.len() {
                        self.lab.files.swap(i, j as usize);
                    }
                }
                Act::Run => self.lab_run(ctx),
                Act::Again => {
                    self.lab.result = None;
                    self.lab.files.clear();
                    self.lab.reset_pages();
                }
                Act::Open(p) => self.open_path(ctx, p),
                Act::Reveal(p) => platform::show_in_folder(&p),
                Act::ToLibrary(files) => {
                    let n = files.len();
                    self.add_pdfs(ctx, files);
                    let _ = n;
                }
            }
        }
    }

    fn lab_home(&mut self, ui: &mut egui::Ui, pal: &Pal, w: f32, acts: &mut Vec<Act>) {
        if self.mobile {
            if back_link(ui, pal, tr("Library")) {
                acts.push(Act::Leave);
            }
            ui.add_space(10.0);
        }
        ui.label(egui::RichText::new(tr("PDF Lab")).color(pal.txt).size(20.0).strong());
        let has_office = !cfg!(target_os = "android");
        let groups: Vec<(&str, Vec<Tool>)> = groups().into_iter().map(|(title, tools)| (title, tools.iter().copied().filter(|t| *t != Tool::Office || has_office).collect())).collect();
        ui.add_space(if self.mobile { 12.0 } else { 22.0 });
        // A wide window: the groups side by side, each a plain list of
        // names, like the menus of a desktop program. A narrow one (or a
        // phone): one list, each tool with a line saying what it does.
        let cols = ((w + 28.0) / 228.0).floor().clamp(1.0, 4.0) as usize;
        if cols >= 2 && !self.mobile {
            let gap = 28.0;
            let cw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            for chunk in groups.chunks(cols) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (title, tools) in chunk {
                        ui.vertical(|ui| {
                            ui.set_width(cw);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            group_head(ui, pal, title, cw);
                            for &t in tools {
                                if tool_row(ui, pal, t, cw, false).clicked() {
                                    acts.push(Act::Tool(t));
                                }
                            }
                        });
                    }
                });
                ui.add_space(26.0);
            }
        } else {
            for (i, (title, tools)) in groups.iter().enumerate() {
                if i > 0 {
                    ui.add_space(18.0);
                }
                ui.spacing_mut().item_spacing.y = 0.0;
                group_head(ui, pal, title, w);
                for (j, &t) in tools.iter().enumerate() {
                    if j > 0 {
                        // A hairline between rows, from under the names.
                        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
                        ui.painter().rect_filled(Rect::from_min_max(Pos2::new(r.left() + 40.0, r.top()), r.max), CornerRadius::ZERO, pal.border.gamma_multiply(0.7));
                    }
                    if tool_row(ui, pal, t, w, true).clicked() {
                        acts.push(Act::Tool(t));
                    }
                }
            }
        }
    }

    fn lab_tool(&mut self, ui: &mut egui::Ui, pal: &Pal, t: Tool, w: f32, acts: &mut Vec<Act>) {
        // Back to the tools, then what this one does.
        if back_link(ui, pal, tr("All tools")) {
            acts.push(Act::Home);
        }
        ui.add_space(10.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(egui::RichText::new(t.name()).color(pal.txt).size(20.0).strong());
        ui.label(egui::RichText::new(t.blurb()).color(pal.txt_dim).size(13.0));
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.add_space(14.0);

        if t == Tool::Office && self.lab.office == Some(None) {
            panel(ui, pal, w, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(tr("This tool uses LibreOffice, which isn't installed. Install it (it's free) and come back.")).color(pal.txt).size(13.5)).wrap());
            });
            return;
        }

        self.lab_files(ui, pal, t, w, acts);
        if self.lab.files.is_empty() {
            return;
        }
        ui.add_space(14.0);
        if t == Tool::Organize {
            self.lab_pages(ui, pal, w);
            ui.add_space(14.0);
        }
        if has_options(t) {
            panel(ui, pal, w, |ui| self.lab_options(ui, pal, t));
            ui.add_space(14.0);
        }
        self.lab_go(ui, pal, t, w, acts);
    }

    /// The files the tool works on.
    fn lab_files(&mut self, ui: &mut egui::Ui, pal: &Pal, t: Tool, w: f32, acts: &mut Vec<Act>) {
        let hovering = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
        if self.lab.files.is_empty() {
            // A place to drop files, with the same choices as buttons.
            let h = 150.0;
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
            let p = ui.painter();
            let hot = hovering || resp.hovered();
            p.rect_filled(r, CornerRadius::same(8), if hot { pal.card_hov } else { pal.card });
            super::topics::dashed_rect(p, r.shrink(1.0), Stroke::new(1.0_f32, if hot { pal.txt_dim } else { pal.border }));
            icon::draw(p, Icon::Import, Rect::from_center_size(r.center() - Vec2::new(0.0, 30.0), Vec2::splat(22.0)), pal.txt_dim);
            let what = match t.takes() {
                Takes::Pdf if self.mobile => if t.many() { tr("Choose documents") } else { tr("Choose a document") },
                Takes::Pictures if self.mobile => tr("Choose pictures"),
                Takes::Pdf if t.many() => tr("Drop documents here"),
                Takes::Pdf => tr("Drop a document here"),
                Takes::Pictures => tr("Drop pictures here"),
                Takes::Office => tr("Drop office documents here"),
            };
            p.text(r.center() + Vec2::new(0.0, 4.0), egui::Align2::CENTER_CENTER, what, egui::FontId::proportional(15.0), pal.txt);
            let sub = if self.mobile { tr("Tap to choose") } else { tr("or click to choose") };
            p.text(r.center() + Vec2::new(0.0, 26.0), egui::Align2::CENTER_CENTER, sub, egui::FontId::proportional(12.5), pal.txt_dim);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                acts.push(Act::Pick);
            }
        } else {
            panel(ui, pal, w, |ui| {
                let n = self.lab.files.len();
                for i in 0..n {
                    let f = &self.lab.files[i];
                    let row_w = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(Vec2::new(row_w, 40.0), Sense::hover());
                    let p = ui.painter();
                    let ic = match t.takes() {
                        Takes::Pictures => Icon::Image,
                        Takes::Office => Icon::Slides,
                        Takes::Pdf => Icon::File,
                    };
                    icon::draw(p, ic, Rect::from_center_size(Pos2::new(r.left() + 12.0, r.center().y), Vec2::splat(18.0)), pal.txt_dim);
                    let mut info = crate::lab::size_text(f.size);
                    if let Some(pg) = f.pages {
                        info = format!("{} · {info}", trf!("{n} pages", n = pg));
                    }
                    let buttons = if t.many() { 3.0 } else { 1.0 } * 30.0;
                    let font = egui::FontId::proportional(14.0);
                    let info_w = p.layout_no_wrap(info.clone(), egui::FontId::proportional(12.0), pal.txt_dim).size().x;
                    let max = (row_w - 36.0 - buttons - info_w - 20.0).max(40.0);
                    let shown = fit_text(p, &f.name, &font, max);
                    p.text(Pos2::new(r.left() + 30.0, r.center().y), egui::Align2::LEFT_CENTER, &shown, font, pal.txt);
                    p.text(Pos2::new(r.right() - buttons - 8.0, r.center().y), egui::Align2::RIGHT_CENTER, info, egui::FontId::proportional(12.0), pal.txt_dim);
                    let name = f.name.clone();
                    if shown != name {
                        ui.interact(r, ui.id().with(("lab-file", i)), Sense::hover()).on_hover_text(name);
                    }
                    // Remove, and for files in an order, move up or down.
                    let mut x = r.right() - 15.0;
                    let mut small = |ui: &mut egui::Ui, ic: Icon, tip: &str, enabled: bool, angle: f32| -> bool {
                        let br = Rect::from_center_size(Pos2::new(x, r.center().y), Vec2::splat(28.0));
                        x -= 30.0;
                        let resp = ui.interact(br, ui.id().with(("lab-btn", i, tip)), if enabled { Sense::click() } else { Sense::hover() });
                        if resp.hovered() && enabled {
                            ui.painter().rect_filled(br, CornerRadius::same(6), pal.card_hov);
                        }
                        icon::draw_turned(ui.painter(), ic, br.shrink(7.0), if enabled { pal.txt_dim } else { pal.txt_dim.gamma_multiply(0.35) }, angle);
                        resp.on_hover_text(tip).clicked() && enabled
                    };
                    if small(ui, Icon::Close, tr("Remove"), true, 0.0) {
                        acts.push(Act::Drop(i));
                    }
                    if t.many() {
                        if small(ui, Icon::ChevronUp, tr("Move down"), i + 1 < n, std::f32::consts::PI) {
                            acts.push(Act::Move(i, 1));
                        }
                        if small(ui, Icon::ChevronUp, tr("Move up"), i > 0, 0.0) {
                            acts.push(Act::Move(i, -1));
                        }
                    }
                    if i + 1 < n {
                        let y = r.bottom() + 1.0;
                        ui.painter().hline(r.left() + 30.0..=r.right(), y, Stroke::new(1.0_f32, pal.border));
                        ui.add_space(2.0);
                    }
                }
            });
        }
        // More files: from disk, or from the library.
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if t.many() || !self.lab.files.is_empty() {
                let label = if t.many() { tr("Add files") } else { tr("Choose another") };
                if btn(ui, pal, label).clicked() {
                    acts.push(Act::Pick);
                }
                ui.add_space(6.0);
            }
            if t.takes() == Takes::Pdf {
                let lib: Vec<(String, String)> = self.data.pdfs.iter().filter(|p| p.path.to_ascii_lowercase().ends_with(".pdf") && std::path::Path::new(&p.path).is_file()).map(|p| (p.name.clone(), p.path.clone())).collect();
                if !lib.is_empty() {
                    let resp = btn(ui, pal, tr("From the library"));
                    let id = ui.id().with("lab-from-library");
                    if resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(id));
                    }
                    egui::popup_below_widget(ui, id, &resp, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                        ui.set_min_width(300.0);
                        ui.add(egui::TextEdit::singleline(&mut self.lab.library_pick).hint_text(tr("Search…")).desired_width(f32::INFINITY));
                        ui.add_space(4.0);
                        let q = self.lab.library_pick.to_lowercase();
                        egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                            for (name, path) in lib.iter().filter(|(n, _)| q.is_empty() || n.to_lowercase().contains(&q)).take(200) {
                                let shown = fit_text(ui.painter(), name, &egui::FontId::proportional(13.5), 280.0);
                                if ui.selectable_label(false, shown).clicked() {
                                    acts.push(Act::FromLibrary(path.clone()));
                                    ui.memory_mut(|m| m.close_popup());
                                }
                            }
                        });
                    });
                }
            }
        });
    }

    /// Organize: the pages as pictures, to reorder, turn and drop.
    fn lab_pages(&mut self, ui: &mut egui::Ui, pal: &Pal, w: f32) {
        let Some(path) = self.lab.first().map(|f| f.path.clone()) else { return };
        if self.lab.order.is_empty() {
            ui.label(egui::RichText::new(tr("Reading the pages…")).color(pal.txt_dim));
            return;
        }
        // Tools for the pages picked (or all of them).
        let mut rot: Option<i32> = None;
        let mut drop_picked = false;
        let mut shift: Option<i32> = None;
        let some = !self.lab.picked.is_empty();
        ui.horizontal(|ui| {
            let which = if some { trf!("{n} picked", n = self.lab.picked.len()) } else { if self.mobile { trf!("{n} pages · tap to pick", n = self.lab.order.len()) } else { trf!("{n} pages · click to pick", n = self.lab.order.len()) } };
            ui.label(egui::RichText::new(which).color(pal.txt_dim).size(13.0));
            if some && ui.add(egui::Label::new(egui::RichText::new(tr("Unpick all")).color(pal.txt).size(13.0).underline()).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.lab.picked.clear();
            }
        });
        ui.add_space(6.0);
        // Turning works on every page when none is picked; the rest need a
        // pick. The row wraps on a narrow screen.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            if btn(ui, pal, tr("Left")).clicked() {
                rot = Some(3);
            }
            if btn(ui, pal, tr("Right")).clicked() {
                rot = Some(1);
            }
            if some {
                if btn(ui, pal, tr("Move back")).clicked() {
                    shift = Some(-1);
                }
                if btn(ui, pal, tr("Move ahead")).clicked() {
                    shift = Some(1);
                }
                if btn(ui, pal, tr("Remove")).clicked() {
                    drop_picked = true;
                }
            }
        });
        if let Some(q) = rot {
            let all = self.lab.picked.is_empty();
            for (i, (_, t)) in self.lab.order.iter_mut().enumerate() {
                if all || self.lab.picked.contains(&i) {
                    *t = ((*t as i32 + q) % 4) as u8;
                }
            }
        }
        // The picked pages move one place, keeping their order.
        if let Some(d) = shift {
            let n = self.lab.order.len();
            let mut idx: Vec<usize> = self.lab.picked.iter().copied().filter(|&i| i < n).collect();
            idx.sort_unstable();
            if d > 0 {
                idx.reverse();
            }
            let mut moved = HashSet::new();
            for i in idx {
                let j = i as i32 + d;
                if j < 0 || j as usize >= n || (moved.contains(&(j as usize))) {
                    moved.insert(i);
                    continue;
                }
                self.lab.order.swap(i, j as usize);
                moved.insert(j as usize);
            }
            self.lab.picked = moved;
        }
        if drop_picked {
            let picked = std::mem::take(&mut self.lab.picked);
            let mut i = 0;
            self.lab.order.retain(|_| {
                let keep = !picked.contains(&i);
                i += 1;
                keep
            });
        }
        ui.add_space(8.0);
        let gap = 10.0;
        let cols = ((w + gap) / (118.0 + gap)).floor().max(2.0) as usize;
        let cw = ((w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        let ch = (cw * 1.32).round();
        let ppp = ui.ctx().pixels_per_point();
        let clip = ui.clip_rect();
        let mut moved: Option<(usize, usize)> = None;
        let mut toggle: Option<usize> = None;
        let n = self.lab.order.len();
        for row in 0..n.div_ceil(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for i in row * cols..((row + 1) * cols).min(n) {
                    let (page, turn) = self.lab.order[i];
                    // A phone scrolls by dragging, so pages move with the
                    // buttons there; elsewhere they can be dragged too.
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(cw, ch), if self.mobile { Sense::click() } else { Sense::click_and_drag() });
                    // Pictures for the pages on screen.
                    if clip.intersects(r) && !self.lab.asked.contains(&page) {
                        self.lab.asked.insert(page);
                        self.worker.send(Req::LabThumb { path: path.clone(), page, width_px: (cw * ppp * 1.2) as u32 });
                    }
                    let picked = self.lab.picked.contains(&i);
                    let p = ui.painter();
                    let hover = resp.hovered();
                    p.rect_filled(r, CornerRadius::same(8), if hover { pal.card_hov } else { pal.card });
                    p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
                    let area = Rect::from_min_max(r.min + Vec2::new(8.0, 8.0), r.max - Vec2::new(8.0, 26.0));
                    if let Some(tex) = self.lab.thumbs.get(&page) {
                        let [tw, th] = tex.size();
                        let (sw, sh) = super::rotate::shown_size((tw as f32, th as f32), turn);
                        let s = (area.width() / sw).min(area.height() / sh);
                        let pr = Rect::from_center_size(area.center(), Vec2::new(sw * s, sh * s));
                        super::rotate::paint_image(p, tex.id(), pr, turn, true);
                        p.rect_stroke(pr, CornerRadius::ZERO, Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Outside);
                    } else {
                        p.rect_filled(area.shrink(10.0), CornerRadius::same(2), pal.panel);
                    }
                    p.text(Pos2::new(r.center().x, r.bottom() - 13.0), egui::Align2::CENTER_CENTER, (page + 1).to_string(), egui::FontId::proportional(12.0), if picked { pal.accent } else { pal.txt_dim });
                    if picked {
                        p.rect_stroke(r, CornerRadius::same(8), Stroke::new(2.0_f32, pal.accent), egui::StrokeKind::Inside);
                    }
                    if resp.clicked() {
                        toggle = Some(i);
                    }
                    // Drag a page onto another to move it there.
                    if !self.mobile {
                        resp.dnd_set_drag_payload(i);
                    }
                    if let Some(from) = resp.dnd_release_payload::<usize>() {
                        moved = Some((*from, i));
                    }
                    if resp.dnd_hover_payload::<usize>().is_some_and(|f| *f != i) {
                        ui.painter().vline(r.left() - gap / 2.0, r.y_range(), Stroke::new(2.5_f32, pal.accent));
                    }
                }
            });
            ui.add_space(gap);
        }
        if let Some(i) = toggle {
            if !self.lab.picked.remove(&i) {
                self.lab.picked.insert(i);
            }
        }
        if let Some((from, to)) = moved {
            if from != to && from < self.lab.order.len() {
                let item = self.lab.order.remove(from);
                self.lab.order.insert(to.min(self.lab.order.len()), item);
                self.lab.picked.clear();
            }
        }
    }

    fn lab_options(&mut self, ui: &mut egui::Ui, pal: &Pal, t: Tool) {
        use super::settings::choice;
        let l = &mut self.lab;
        let pages_box = |ui: &mut egui::Ui, text: &mut String, label: &str, hint: &str| {
            ui.label(egui::RichText::new(label).color(pal.txt).size(15.0));
            ui.add_space(4.0);
            field(ui, pal, text, hint, false);
            ui.add_space(10.0);
        };
        match t {
            Tool::Split => {
                if let Some(i) = choice(ui, pal, tr("Split into"), None, &[tr("Single pages"), tr("Groups of pages"), tr("Ranges")], Some(l.split_by as usize)) {
                    l.split_by = [SplitBy::EachPage, SplitBy::Every, SplitBy::Ranges][i];
                }
                match l.split_by {
                    SplitBy::Every => {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(tr("Pages in each file")).color(pal.txt).size(14.0));
                            ui.add(egui::DragValue::new(&mut l.every).range(1..=9999));
                        });
                    }
                    SplitBy::Ranges => pages_box(ui, &mut l.ranges, tr("One file for each range"), "1-3, 4-10, 11-"),
                    SplitBy::EachPage => {}
                }
            }
            Tool::Extract => pages_box(ui, &mut l.ranges, tr("Pages to keep, in order"), "1-3, 7, 10-"),
            Tool::Remove => pages_box(ui, &mut l.ranges, tr("Pages to remove"), "2, 5-6"),
            Tool::Rotate => {
                if let Some(i) = choice(ui, pal, tr("Turn"), None, &[tr("Right"), tr("Upside down"), tr("Left")], Some(l.turn as usize - 1)) {
                    l.turn = i as u8 + 1;
                }
                pages_box(ui, &mut l.ranges, tr("Only these pages (empty: all)"), "1-3, 8");
            }
            Tool::ToImages => {
                if let Some(i) = choice(ui, pal, tr("Format"), None, &["JPG", "PNG"], Some(!l.jpeg as usize)) {
                    l.jpeg = i == 0;
                }
                if let Some(i) = choice(ui, pal, tr("Sharpness"), Some(tr("Dots per inch: 150 for the screen, 300 for print")), &["72", "150", "300"], Some(l.dpi)) {
                    l.dpi = i;
                }
                pages_box(ui, &mut l.ranges, tr("Only these pages (empty: all)"), "1-3, 8");
            }
            Tool::FromImages => {
                if let Some(i) = choice(ui, pal, tr("Page size"), None, &[tr("Like the picture"), "A4", tr("Letter")], Some(l.paper)) {
                    l.paper = i;
                }
                if let Some(i) = choice(ui, pal, tr("Margin"), None, &[tr("None"), tr("Small"), tr("Large")], Some(l.margin)) {
                    l.margin = i;
                }
            }
            Tool::Numbers => {
                if let Some(i) = choice(ui, pal, tr("Where"), None, &[tr("Bottom"), tr("Bottom right"), tr("Bottom left"), tr("Top"), tr("Top right")], Some(l.spot)) {
                    l.spot = i;
                }
                if let Some(i) = choice(ui, pal, tr("Size"), None, &[tr("Small"), tr("Normal"), tr("Large")], Some(l.num_size)) {
                    l.num_size = i;
                }
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr("First number")).color(pal.txt).size(14.0));
                    ui.add(egui::DragValue::new(&mut l.start).range(1..=99999));
                    ui.add_space(16.0);
                    ui.label(egui::RichText::new(tr("Starting on page")).color(pal.txt).size(14.0));
                    ui.add(egui::DragValue::new(&mut l.from).range(1..=99999));
                });
            }
            Tool::Watermark => {
                ui.label(egui::RichText::new(tr("Text")).color(pal.txt).size(15.0));
                ui.add_space(4.0);
                field(ui, pal, &mut l.mark, tr("CONFIDENTIAL"), false);
                ui.add_space(10.0);
                if check(ui, pal, tr("Across the diagonal"), l.diagonal) {
                    l.diagonal = !l.diagonal;
                }
                ui.add_space(8.0);
                const STRENGTH: [f32; 3] = [0.15, 0.3, 0.5];
                let now = STRENGTH.iter().position(|o| (o - l.opacity).abs() < 0.01);
                if let Some(i) = choice(ui, pal, tr("Strength"), None, &[tr("Faint"), tr("Medium"), tr("Strong")], now) {
                    l.opacity = STRENGTH[i];
                }
            }
            Tool::Crop => {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(tr("Trim each side by")).color(pal.txt).size(14.0));
                    ui.add(egui::DragValue::new(&mut l.crop_mm).range(0.0..=80.0).speed(0.5).suffix(" mm"));
                });
            }
            Tool::Compress => {
                if let Some(i) = choice(ui, pal, tr("How much"), Some(tr("Text stays sharp; pictures get lighter")), &[tr("A little"), tr("Recommended"), tr("A lot")], Some(l.level)) {
                    l.level = i;
                }
            }
            Tool::Unlock => {
                ui.label(egui::RichText::new(tr("Password")).color(pal.txt).size(15.0));
                ui.add_space(4.0);
                field(ui, pal, &mut l.password, "", true);
            }
            _ => {}
        }
    }

    /// Where the new files go, the button, and what came of it.
    fn lab_go(&mut self, ui: &mut egui::Ui, pal: &Pal, t: Tool, w: f32, acts: &mut Vec<Act>) {
        let running = self.lab.running;
        let label = match running {
            Some((_, done)) => format!("{} {}%", tr("Working…"), (done * 100.0).round() as i32),
            None => {
                let name = match t {
                    Tool::Merge => trf!("Merge {n} documents", n = self.lab.files.len()),
                    Tool::FromImages => trf!("Make a PDF of {n} pictures", n = self.lab.files.len()),
                    Tool::Office => trf!("Convert {n} documents", n = self.lab.files.len()),
                    _ => t.name().to_string(),
                };
                // "…": a dialog asks where before anything is written.
                if platform::builtin_picker() { name } else { name + "…" }
            }
        };
        let font = egui::FontId::proportional(14.0);
        let bw = (ui.painter().layout_no_wrap(label.clone(), font.clone(), pal.txt).size().x + 32.0).max(120.0).min(w);
        let mobile = self.mobile;
        // A thin line fills as the work goes on.
        let (line, _) = ui.allocate_exact_size(Vec2::new(w, 2.0), Sense::hover());
        if let Some((_, done)) = running {
            ui.painter().rect_filled(line, CornerRadius::ZERO, pal.border);
            ui.painter().rect_filled(Rect::from_min_size(line.min, Vec2::new(w * done.clamp(0.0, 1.0), 2.0)), CornerRadius::ZERO, pal.accent);
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        ui.add_space(8.0);
        let button = |ui: &mut egui::Ui, width: f32, h: f32| -> Option<Act> {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(width, h), if running.is_some() { Sense::hover() } else { Sense::click() });
            let p = ui.painter();
            if running.is_some() {
                p.rect_stroke(r, CornerRadius::same(7), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
            } else {
                p.rect_filled(r, CornerRadius::same(7), if resp.hovered() { super::tabs::lerp_color(pal.accent, pal.txt, 0.12) } else { pal.accent });
            }
            let shown = fit_text(p, &label, &font, width - 16.0);
            p.text(r.center(), egui::Align2::CENTER_CENTER, shown, font.clone(), if running.is_some() { pal.txt_dim } else { pal.on_accent });
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked().then_some(Act::Run)
        };
        if mobile {
            // A phone: the button across the screen, where the thumb is.
            // There is no dialog on a phone: say where the files go.
            ui.label(egui::RichText::new(tr("Saved next to the original")).color(pal.txt_dim).size(13.0));
            ui.add_space(8.0);
            acts.extend(button(ui, w, 48.0));
        } else {
            let got = ui.allocate_ui_with_layout(Vec2::new(w, 36.0), egui::Layout::right_to_left(egui::Align::Center), |ui| button(ui, bw, 36.0));
            acts.extend(got.inner);
        }
        // The result.
        if let Some(res) = &self.lab.result {
            ui.add_space(14.0);
            match res {
                Ok(done) => {
                    let files = done.files.clone();
                    let note = done.note.clone();
                    panel(ui, pal, w, |ui| {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                            icon::draw(ui.painter(), Icon::Success, ir, pal.txt_dim);
                            let head = if files.len() == 1 { tr("Done").to_string() } else { trf!("Done: {n} files", n = files.len()) };
                            ui.label(egui::RichText::new(head).color(pal.txt).size(14.5));
                            if let Some(n) = &note {
                                ui.label(egui::RichText::new(n).color(pal.txt_dim).size(13.0));
                            }
                        });
                        ui.add_space(6.0);
                        for f in files.iter().take(4) {
                            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            let shown = fit_text(ui.painter(), &name, &egui::FontId::proportional(13.0), ui.available_width());
                            ui.label(egui::RichText::new(shown).color(pal.txt_dim).size(13.0));
                        }
                        if files.len() > 4 {
                            ui.label(egui::RichText::new(trf!("and {n} more", n = files.len() - 4)).color(pal.txt_dim).size(13.0));
                        }
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            let pdfs: Vec<PathBuf> = files.iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))).cloned().collect();
                            if pdfs.len() == 1 && btn(ui, pal, tr("Open")).clicked() {
                                acts.push(Act::Open(pdfs[0].clone()));
                            }
                            if !cfg!(target_os = "android") {
                                if let Some(f) = files.first() {
                                    if btn(ui, pal, tr("Show in folder")).clicked() {
                                        acts.push(Act::Reveal(f.clone()));
                                    }
                                }
                            }
                            if !pdfs.is_empty() && btn(ui, pal, tr("Add to the library")).clicked() {
                                acts.push(Act::ToLibrary(pdfs.clone()));
                            }
                            if btn(ui, pal, tr("Start over")).clicked() {
                                acts.push(Act::Again);
                            }
                        });
                    });
                }
                Err(e) => {
                    let e = e.clone();
                    panel(ui, pal, w, |ui| {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            icon::draw(ui.painter(), Icon::Error, ir, DANGER);
                            ui.add(egui::Label::new(egui::RichText::new(e).color(pal.txt).size(14.0)).wrap());
                        });
                    });
                }
            }
        }
    }
}

/// A line to write in, framed so it reads as one on a card.
fn field(ui: &mut egui::Ui, pal: &Pal, text: &mut String, hint: &str, password: bool) {
    egui::Frame::new()
        .fill(pal.bg)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(text).hint_text(hint).password(password).frame(false).desired_width(f32::INFINITY).font(egui::FontId::proportional(14.5)));
        });
}

/// A secondary button: its words in a hairline outline, nothing more.
fn btn(ui: &mut egui::Ui, pal: &Pal, label: &str) -> egui::Response {
    let font = egui::FontId::proportional(13.5);
    let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.txt).size().x + 24.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(6), pal.card_hov);
    }
    p.rect_stroke(r, CornerRadius::same(6), Stroke::new(1.0_f32, pal.border), egui::StrokeKind::Inside);
    p.text(r.center(), egui::Align2::CENTER_CENTER, label, font, pal.txt);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A box to tick, with its label beside it. Returns true when clicked.
fn check(ui: &mut egui::Ui, pal: &Pal, label: &str, on: bool) -> bool {
    let font = egui::FontId::proportional(14.0);
    let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.txt).size().x + 28.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    let p = ui.painter();
    let b = Rect::from_center_size(Pos2::new(r.left() + 8.0, r.center().y), Vec2::splat(16.0));
    if on {
        p.rect_filled(b, CornerRadius::same(3), pal.accent);
        p.line_segment([b.left_center() + Vec2::new(3.5, 0.5), b.center() + Vec2::new(-1.0, 4.0)], Stroke::new(1.8_f32, pal.on_accent));
        p.line_segment([b.center() + Vec2::new(-1.0, 4.0), b.right_top() + Vec2::new(-3.5, 4.0)], Stroke::new(1.8_f32, pal.on_accent));
    } else {
        p.rect_stroke(b, CornerRadius::same(3), Stroke::new(1.2_f32, if resp.hovered() { pal.txt_dim } else { pal.border }), egui::StrokeKind::Inside);
    }
    p.text(Pos2::new(r.left() + 26.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, pal.txt);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// "‹ Back to …", as a line of text with room to tap.
fn back_link(ui: &mut egui::Ui, pal: &Pal, label: &str) -> bool {
    let font = egui::FontId::proportional(13.5);
    let w = ui.painter().layout_no_wrap(label.to_string(), font.clone(), pal.txt).size().x + 26.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    let c = if resp.hovered() { pal.txt } else { pal.txt_dim };
    icon::draw_turned(ui.painter(), Icon::ChevronRight, Rect::from_center_size(Pos2::new(r.left() + 7.0, r.center().y), Vec2::splat(15.0)), c, std::f32::consts::PI);
    ui.painter().text(Pos2::new(r.left() + 20.0, r.center().y), egui::Align2::LEFT_CENTER, label, font, c);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Ask where the job's new file (or folder of files) goes, starting from
/// the name and place it would have had. False when the person cancels.
#[cfg(not(target_os = "android"))]
fn ask_where(job: &mut Job) -> bool {
    match job {
        Job::Merge { out, .. }
        | Job::Pages { out, .. }
        | Job::FromImages { out, .. }
        | Job::Numbers { out, .. }
        | Job::Watermark { out, .. }
        | Job::Compress { out, .. }
        | Job::Crop { out, .. }
        | Job::Unlock { out, .. }
        | Job::Repair { out, .. }
        | Job::Text { out, .. } => {
            let ext = out.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
            let kind = if ext == "txt" { tr("Text") } else { "PDF" };
            let mut d = rfd::FileDialog::new().set_title(tr("Save as")).add_filter(kind, &[ext.as_str()]);
            if let Some(name) = out.file_name() {
                d = d.set_file_name(name.to_string_lossy());
            }
            if let Some(dir) = out.parent() {
                d = d.set_directory(dir);
            }
            match d.save_file() {
                Some(mut p) => {
                    if p.extension().is_none() {
                        p.set_extension(&ext);
                    }
                    *out = p;
                    true
                }
                None => false,
            }
        }
        // Several files: they go in a folder of their own, inside the
        // folder chosen.
        Job::Split { dir, .. } | Job::ToImages { dir, .. } => {
            let name = dir.file_name().map(|n| n.to_os_string()).unwrap_or_default();
            let mut d = rfd::FileDialog::new().set_title(tr("Where should the new files go?"));
            if let Some(parent) = dir.parent() {
                d = d.set_directory(parent);
            }
            match d.pick_folder() {
                Some(f) => {
                    *dir = crate::lab::unique(&f.join(name));
                    true
                }
                None => false,
            }
        }
    }
}

#[cfg(target_os = "android")]
fn ask_where(_: &mut Job) -> bool {
    true
}

fn has_options(t: Tool) -> bool {
    !matches!(t, Tool::Merge | Tool::Organize | Tool::Office | Tool::Text | Tool::Repair)
}

/// A raised panel the width of the page.
fn panel(ui: &mut egui::Ui, pal: &Pal, w: f32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(w - 30.0);
            add(ui);
        });
}

/// A group's name over its tools, small and dim, with a rule under it.
fn group_head(ui: &mut egui::Ui, pal: &Pal, title: &str, w: f32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
    let font = egui::FontId::proportional(11.5);
    let text = fit_text(ui.painter(), &title.to_uppercase(), &font, w);
    ui.painter().text(Pos2::new(r.left(), r.top() + 8.0), egui::Align2::LEFT_CENTER, text, font, pal.txt_dim);
    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(r.left(), r.bottom() - 1.0), Vec2::new(w, 1.0)), CornerRadius::ZERO, pal.border);
    ui.add_space(4.0);
}

/// A tool on the Lab's first page: its icon and name, as a row of a list.
/// With `blurb`, what it does goes on a second line (for touch, where there
/// is no hover to tell it); without, it's the hover text.
fn tool_row(ui: &mut egui::Ui, pal: &Pal, t: Tool, w: f32, blurb: bool) -> egui::Response {
    let h = if blurb { 56.0 } else { 34.0 };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let p = ui.painter();
    let hot = resp.hovered() || resp.is_pointer_button_down_on();
    if hot {
        p.rect_filled(r.expand2(Vec2::new(6.0, 0.0)), CornerRadius::same(6), pal.card_hov);
    }
    let ic = Rect::from_center_size(Pos2::new(r.left() + 12.0, r.center().y), Vec2::splat(17.0));
    icon::draw(p, t.icon(), ic, if hot { pal.txt } else { pal.txt_dim });
    let tx = r.left() + 40.0;
    let max = (r.right() - tx - 4.0).max(20.0);
    let name_font = egui::FontId::proportional(14.5);
    let name = fit_text(p, t.name(), &name_font, max);
    let mut cut = name != t.name();
    if blurb {
        let blurb_font = egui::FontId::proportional(12.5);
        let line = fit_text(p, t.blurb(), &blurb_font, max);
        cut |= line != t.blurb();
        p.text(Pos2::new(tx, r.center().y - 9.0), egui::Align2::LEFT_CENTER, &name, name_font, pal.txt);
        p.text(Pos2::new(tx, r.center().y + 10.0), egui::Align2::LEFT_CENTER, &line, blurb_font, pal.txt_dim);
    } else {
        p.text(Pos2::new(tx, r.center().y), egui::Align2::LEFT_CENTER, &name, name_font, pal.txt);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if blurb && !cut {
        resp
    } else {
        resp.on_hover_text(format!("{} — {}", t.name(), t.blurb()))
    }
}
