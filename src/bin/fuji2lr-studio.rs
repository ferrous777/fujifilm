//! fuji2lr studio: drop a photo, adjust a recipe, and see it rendered as you go.
//!
//! Drag a JPEG, PNG or RAF onto the window to open it, a recipe file (.yaml) to pick from
//! its recipes, or a .cube LUT to use in place of the built-in film look. A recipe can carry a
//! colour grade of its own, picked from the grades on the right. Export writes the
//! recipe on screen as a Lightroom preset beside the photo.
//!
//! A histogram at the bottom left shows red, green, blue and luminance. Dragging across it,
//! or across the photo, moves one split: the original to its left, the recipe to its right.
//!
//! The right side is what can be put on the photo with a click, two to a row, each with a
//! small preview of the open photo: every film simulation, then the recipe file's presets.
//! Previews can be switched off, leaving lists of names.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use fuji2lr::grade::{Grade, Luts};
use fuji2lr::looks::Lut3d;
use fuji2lr::recipe::WhiteBalance;
use fuji2lr::recipe::{
    DynamicRange, GrainSize, Recipe, Sensor, Simulation, Strength, WhiteBalanceMode,
};
use fuji2lr::render::{Image, render_recipe, render_selection};
use fuji2lr::tools::Mattes;
use fuji2lr::tools::analyse::{Analyst, MODELS, models_dir};
use fuji2lr::{PresetIds, load_recipes, write_new_file, write_new_xmp};

/// The preview is rendered at most this many pixels on its long side.
const PREVIEW_SIDE: usize = 1600;
/// A gallery preview is rendered at most this many pixels on its long side.
const THUMB_SIDE: usize = 240;
/// How wide the gallery on the right is, and how many presets sit side by side in it.
const GALLERY_WIDTH: f32 = 300.0;
const GALLERY_COLUMNS: usize = 2;
/// How tall the histogram at the bottom of the controls is.
const HISTOGRAM_HEIGHT: f32 = 120.0;
/// Where exported presets go, beside the photo.
const PRESET_FOLDER: &str = "Fuji2LR Presets";
/// Where exported photos go, beside the photo, and the longest side they are rendered at:
/// a full-size render holds several copies of the picture in memory at once.
const PHOTO_FOLDER: &str = "Fuji2LR Photos";
const EXPORT_SIDE: usize = 6000;
const EXPORT_QUALITY: u8 = 93;

fn main() -> eframe::Result {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("fuji2lr studio")
            .with_inner_size([1280.0, 820.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "fuji2lr studio",
        options,
        Box::new(move |cc| {
            let mut app = Studio::new(cc.egui_ctx.clone());
            for path in &args {
                app.open(path);
            }
            Ok(Box::new(app))
        }),
    )
}

/// A render for the worker: the latest one wins.
struct Job {
    generation: u64,
    photo: Arc<Image>,
    recipe: Recipe,
    lut: Option<Arc<Lut3d>>,
    /// The recipe's own colour grade, already found.
    grade: Option<Arc<Lut3d>>,
    /// What is known about the photo, for nodes that select by its subject or depth.
    mattes: Option<Arc<Mattes>>,
    /// The node whose selection is wanted in place of the picture: white where it works.
    show: Option<usize>,
}

/// What a gallery preview shows: a film simulation by itself, a colour grade by itself, or a
/// preset of the recipe file, each by its place in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tile {
    Simulation(usize),
    Grade(usize),
    Preset(usize),
}

/// A gallery preview for the worker: one tile of the set numbered `set`.
struct ThumbJob {
    set: u64,
    tile: Tile,
    photo: Arc<Image>,
    recipe: Recipe,
    lut: Option<Arc<Lut3d>>,
    /// The recipe's own colour grade, already found.
    grade: Option<Arc<Lut3d>>,
    /// What is known about the photo, for nodes that select by its subject or depth.
    mattes: Option<Arc<Mattes>>,
}

/// What the analyst answers about a photo: its number, and its planes or what went wrong.
type Looked = (u64, Result<Mattes, String>);

struct Studio {
    recipe: Recipe,
    recipes: Vec<Recipe>,
    /// Which of `recipes` the recipe on screen started from. Kept by position, not by name:
    /// the name can be edited, and two presets can share one.
    selected: Option<usize>,
    /// Whether the gallery shows a small preview of each preset, or only its name.
    show_previews: bool,
    /// The gallery's preview of each recipe, once rendered; same order as `recipes`.
    thumbs: Vec<Option<egui::TextureHandle>>,
    /// The gallery's preview of each film simulation; same order as `Simulation::ALL`.
    simulation_thumbs: Vec<Option<egui::TextureHandle>>,
    /// The gallery's preview of each built-in colour grade; same order as `Grade::ALL`.
    grade_thumbs: Vec<Option<egui::TextureHandle>>,
    /// The LUTs recipes have named so far.
    luts: Luts,
    /// The open photo's subject and depth, once the analyst has found them.
    mattes: Option<Arc<Mattes>>,
    /// Numbers the open photo, so an answer about an earlier one is dropped.
    photo_number: u64,
    /// Photos for the analyst to look at, and what it found.
    looks: Sender<(u64, Arc<Image>)>,
    looked: Receiver<Looked>,
    /// Which of the recipe's nodes are switched off here, by place. Not part of the recipe:
    /// it is for seeing what a node does.
    nodes_off: Vec<bool>,
    /// The node whose selection is shown in place of the picture, if any.
    showing: Option<usize>,
    /// Whether a photo is being exported, and how each export ended.
    exporting: bool,
    exported_tx: Sender<Result<PathBuf, String>>,
    exported: Receiver<Result<PathBuf, String>>,
    /// Where the models are kept, and whether they are being fetched now.
    models: PathBuf,
    fetching: bool,
    fetched_tx: Sender<Result<(), String>>,
    fetched: Receiver<Result<(), String>>,
    /// The photo at preview size, which every gallery preview is rendered from.
    thumb_photo: Option<Arc<Image>>,
    /// Numbers the current set of previews. A new photo, recipe file or LUT starts a new
    /// set; the worker drops what is left of an older one, and its results are not shown.
    thumb_set: Arc<AtomicU64>,
    thumb_jobs: Sender<ThumbJob>,
    thumb_results: Receiver<(u64, Tile, Image)>,
    recipe_file: Option<PathBuf>,
    photo: Option<Arc<Image>>,
    photo_path: Option<PathBuf>,
    lut: Option<Arc<Lut3d>>,
    lut_name: Option<String>,
    original: Option<egui::TextureHandle>,
    rendered: Option<egui::TextureHandle>,
    /// How the photo's tones are spread before and after the recipe (and any LUT).
    histogram_before: Option<Histogram>,
    histogram_after: Option<Histogram>,
    /// Where the before/after split sits, 0 (all after) to 1 (all before).
    split: f32,
    /// The newest render asked for; only its result is shown.
    generation: u64,
    jobs: Sender<Job>,
    results: Receiver<(u64, Image)>,
    status: String,
}

impl Studio {
    fn new(ctx: egui::Context) -> Self {
        let (ctx_for_thumbs, thumb_set_ctx) = (ctx.clone(), ctx.clone());
        let (jobs, job_rx) = channel::<Job>();
        let (result_tx, results) = channel();
        std::thread::spawn(move || {
            while let Ok(mut job) = job_rx.recv() {
                // Skip to the newest request; older ones are already out of date.
                while let Ok(newer) = job_rx.try_recv() {
                    job = newer;
                }
                let mattes = job.mattes.as_deref().cloned().unwrap_or_default();
                let lut = job.lut.as_deref();
                let selection = job.show.and_then(|node| {
                    render_selection(&job.photo, &job.recipe, lut, &mattes.scene(), node)
                });
                let image = selection.unwrap_or_else(|| {
                    render_recipe(
                        &job.photo,
                        &job.recipe,
                        lut,
                        job.grade.as_deref(),
                        &mattes.scene(),
                    )
                });
                if result_tx.send((job.generation, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        // Gallery previews are rendered apart from the main photo, so a file of many
        // presets never holds up the photo being adjusted.
        let (thumb_jobs, thumb_job_rx) = channel::<ThumbJob>();
        let (thumb_tx, thumb_results) = channel();
        let thumb_set = Arc::new(AtomicU64::new(0));
        let (newest_set, thumb_ctx) = (thumb_set.clone(), ctx_for_thumbs);
        std::thread::spawn(move || {
            while let Ok(job) = thumb_job_rx.recv() {
                if !is_current(job.set, newest_set.load(Ordering::Relaxed)) {
                    continue;
                }
                let mattes = job.mattes.as_deref().cloned().unwrap_or_default();
                let image = render_recipe(
                    &job.photo,
                    &job.recipe,
                    job.lut.as_deref(),
                    job.grade.as_deref(),
                    &mattes.scene(),
                );
                if thumb_tx.send((job.set, job.tile, image)).is_err() {
                    return;
                }
                thumb_ctx.request_repaint();
            }
        });
        // The analyst looks at each photo once, apart from the renders, and keeps its
        // models loaded between photos.
        let models = models_dir();
        let (looks, look_rx) = channel::<(u64, Arc<Image>)>();
        let (looked_tx, looked) = channel::<Looked>();
        let (analyst_dir, analyst_ctx) = (models.clone(), thumb_set_ctx);
        std::thread::spawn(move || {
            let mut analyst = Analyst::new(analyst_dir);
            while let Ok(mut job) = look_rx.recv() {
                while let Ok(newer) = look_rx.try_recv() {
                    job = newer;
                }
                let (number, photo) = job;
                let planes = analyst.can_find();
                let found = analyst.look(&photo, &planes).map_err(|e| format!("{e:#}"));
                if looked_tx.send((number, found)).is_err() {
                    return;
                }
                analyst_ctx.request_repaint();
            }
        });
        let (fetched_tx, fetched) = channel();
        let (exported_tx, exported) = channel();
        Self {
            nodes_off: Vec::new(),
            showing: None,
            exporting: false,
            exported_tx,
            exported,
            mattes: None,
            photo_number: 0,
            looks,
            looked,
            models,
            fetching: false,
            fetched_tx,
            fetched,
            recipe: Recipe::new("My Recipe", Simulation::ClassicChrome),
            recipes: Vec::new(),
            selected: None,
            show_previews: true,
            thumbs: Vec::new(),
            simulation_thumbs: vec![None; Simulation::ALL.len()],
            grade_thumbs: vec![None; Grade::ALL.len()],
            luts: Luts::new(),
            thumb_photo: None,
            thumb_set,
            thumb_jobs,
            thumb_results,
            recipe_file: None,
            photo: None,
            photo_path: None,
            lut: None,
            lut_name: None,
            original: None,
            rendered: None,
            histogram_before: None,
            histogram_after: None,
            split: 0.0,
            generation: 0,
            jobs,
            results,
            status: "Drop a photo, a recipe file or a .cube LUT onto the window.".into(),
        }
    }

    /// Opens whatever was dropped or named on the command line.
    fn open(&mut self, path: &Path) {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let result = match ext.as_str() {
            "yaml" | "yml" => load_recipes(path).map(|recipes| {
                self.recipe = recipes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| self.recipe.clone());
                self.status = format!("{} recipes from {}", recipes.len(), file_name(path));
                self.selected = (!recipes.is_empty()).then_some(0);
                self.recipes = recipes;
                self.reset_nodes();
                self.recipe_file = Some(path.to_path_buf());
            }),
            "cube" => Lut3d::load(path).map(|lut| {
                self.lut = Some(Arc::new(lut));
                self.lut_name = Some(file_name(path));
                self.status = format!("Using {} in place of the built-in look", file_name(path));
            }),
            _ => Image::open(path).map(|photo| {
                self.thumb_photo = Some(Arc::new(photo.downscaled(THUMB_SIDE)));
                let preview = Arc::new(photo.downscaled(PREVIEW_SIDE));
                self.look_at(preview.clone());
                self.photo = Some(preview);
                self.photo_path = Some(path.to_path_buf());
                self.original = None;
                self.rendered = None;
                self.histogram_before = None;
                self.histogram_after = None;
                self.status = file_name(path);
            }),
        };
        if let Err(e) = result {
            self.status = format!("Couldn't open {}: {e:#}", file_name(path));
        }
        self.request_render();
        // A new photo, recipe file or LUT changes every preview.
        self.request_thumbs();
    }

    /// Asks the analyst for a new photo's subject and depth. Until it answers, nodes that
    /// select by them are left out.
    fn look_at(&mut self, photo: Arc<Image>) {
        self.mattes = None;
        self.photo_number += 1;
        let _ = self.looks.send((self.photo_number, photo));
    }

    /// Takes what the analyst found, unless another photo has been opened since.
    fn take_look(&mut self, number: u64, found: Result<Mattes, String>) {
        if !is_current(number, self.photo_number) {
            return;
        }
        match found {
            Ok(mattes) if mattes == Mattes::default() => {}
            Ok(mattes) => {
                self.mattes = Some(Arc::new(mattes));
                self.request_render();
                self.request_thumbs();
            }
            Err(e) => self.status = format!("Couldn't find the subject and depth: {e}"),
        }
    }

    /// The models nodes need that aren't in the models folder yet.
    fn models_missing(&self) -> Vec<&'static str> {
        MODELS
            .iter()
            .filter(|model| !model.is_present(&self.models))
            .map(|model| model.plane)
            .collect()
    }

    /// Downloads the models in the background; the open photo is looked at when they are in.
    fn fetch_models(&mut self, ctx: &egui::Context) {
        if self.fetching {
            return;
        }
        self.fetching = true;
        self.status = "Fetching the subject and depth models (about 71 MB)…".into();
        let (dir, done, ctx) = (self.models.clone(), self.fetched_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let result = MODELS
                .iter()
                .try_for_each(|model| model.fetch(&dir).map(|_| ()))
                .map_err(|e| format!("{e:#}"));
            let _ = done.send(result);
            ctx.request_repaint();
        });
    }

    /// Takes the end of a fetch: with the models in, the open photo is looked at.
    fn take_fetch(&mut self, result: Result<(), String>) {
        self.fetching = false;
        match result {
            Ok(()) => {
                self.status = "The models are in.".into();
                if let Some(photo) = self.photo.clone() {
                    self.look_at(photo);
                }
            }
            Err(e) => self.status = format!("Couldn't fetch the models: {e}"),
        }
    }

    /// The LUT of a recipe's colour grade, if it names one. One that can't be read is told in
    /// the status line and left off.
    fn grade_of(&mut self, recipe: &Recipe) -> Option<Arc<Lut3d>> {
        let name = recipe.lut.as_deref()?;
        let dir = self.recipe_file.as_deref().and_then(Path::parent);
        match self.luts.get(name, dir) {
            Ok(lut) => Some(lut),
            Err(e) => {
                self.status = format!("Couldn't use the grade: {e:#}");
                None
            }
        }
    }

    /// Starts a new set of gallery previews from the open photo: one for each film
    /// simulation, one for each colour grade, then one for each recipe. With previews switched off, or no photo yet,
    /// nothing is rendered.
    fn request_thumbs(&mut self) {
        let set = self.thumb_set.fetch_add(1, Ordering::Relaxed) + 1;
        self.thumbs = vec![None; self.recipes.len()];
        self.simulation_thumbs = vec![None; Simulation::ALL.len()];
        self.grade_thumbs = vec![None; Grade::ALL.len()];
        let Some(photo) = self.thumb_photo.clone() else {
            return;
        };
        if !self.show_previews {
            return;
        }
        // A simulation's preview is the simulation alone, with every other setting neutral,
        // so the pictures show the films themselves and stay put while a recipe is adjusted.
        let simulations = Simulation::ALL
            .iter()
            .enumerate()
            .map(|(index, &simulation)| {
                (
                    Tile::Simulation(index),
                    Recipe::new(simulation.name(), simulation),
                )
            });
        // A grade's preview is the grade alone, on the standard film.
        let grades = Grade::ALL.iter().enumerate().map(|(index, grade)| {
            let mut recipe = Recipe::new(grade.name, Simulation::Provia);
            recipe.lut = Some(grade.name.to_owned());
            (Tile::Grade(index), recipe)
        });
        let presets = self
            .recipes
            .iter()
            .enumerate()
            .map(|(index, recipe)| (Tile::Preset(index), recipe.clone()));
        let tiles: Vec<(Tile, Recipe)> = simulations.chain(grades).chain(presets).collect();
        for (tile, recipe) in tiles {
            let grade = self.grade_of(&recipe);
            let _ = self.thumb_jobs.send(ThumbJob {
                set,
                tile,
                photo: photo.clone(),
                recipe,
                lut: self.lut.clone(),
                grade,
                mattes: self.mattes.clone(),
            });
        }
    }

    /// What can be put on the photo with a click, on the right: every film simulation, every
    /// colour grade, then the presets of the recipe file.
    fn gallery(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading("Looks");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut previews = self.show_previews;
                if ui
                    .checkbox(&mut previews, "Previews")
                    .on_hover_text("Show each one on the open photo, or only its name")
                    .changed()
                {
                    self.set_previews(previews);
                }
            });
        });
        ui.add_space(4.0);
        let mut picked = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::CollapsingHeader::new("Film simulations")
                .default_open(true)
                .show(ui, |ui| {
                    let names: Vec<&str> = Simulation::ALL.iter().map(|s| s.name()).collect();
                    let current = Simulation::ALL
                        .iter()
                        .position(|&s| s == self.recipe.base_simulation);
                    if let Some(index) = preset_gallery(
                        ui,
                        "simulations",
                        &names,
                        &self.simulation_thumbs,
                        current,
                        self.show_previews,
                    ) {
                        picked = Some(Tile::Simulation(index));
                    }
                });
            egui::CollapsingHeader::new("Colour grades")
                .default_open(true)
                .show(ui, |ui| {
                    let names: Vec<&str> = Grade::ALL.iter().map(|g| g.name).collect();
                    let current = self
                        .recipe
                        .lut
                        .as_deref()
                        .and_then(Grade::named)
                        .and_then(|on| Grade::ALL.iter().position(|g| g.name == on.name));
                    if let Some(index) = preset_gallery(
                        ui,
                        "grades",
                        &names,
                        &self.grade_thumbs,
                        current,
                        self.show_previews,
                    ) {
                        picked = Some(Tile::Grade(index));
                    }
                    ui.label(
                        egui::RichText::new("Click the grade in use again to take it off.")
                            .small()
                            .weak(),
                    );
                });
            egui::CollapsingHeader::new("Presets")
                .default_open(true)
                .show(ui, |ui| {
                    if self.recipes.is_empty() {
                        ui.label(
                            egui::RichText::new(
                                "Drop a recipe file (.yaml) to list its presets here.",
                            )
                            .weak(),
                        );
                        return;
                    }
                    let names: Vec<&str> = self
                        .recipes
                        .iter()
                        .map(|r| r.preset_name.as_str())
                        .collect();
                    if let Some(index) = preset_gallery(
                        ui,
                        "presets",
                        &names,
                        &self.thumbs,
                        self.selected,
                        self.show_previews,
                    ) {
                        picked = Some(Tile::Preset(index));
                    }
                });
        });
        match picked {
            Some(Tile::Simulation(index)) => self.pick_simulation(index),
            Some(Tile::Grade(index)) => self.pick_grade(index),
            Some(Tile::Preset(index)) => self.pick(index),
            None => {}
        }
    }

    /// Puts film simulation `index` of `Simulation::ALL` on the photo, keeping the recipe's
    /// other settings: it changes the film, as the camera's own menu does.
    fn pick_simulation(&mut self, index: usize) {
        self.recipe.base_simulation = Simulation::ALL[index];
        self.request_render();
    }

    /// Puts colour grade `index` of `Grade::ALL` on the recipe, keeping everything else; the
    /// grade already in use is taken off instead.
    fn pick_grade(&mut self, index: usize) {
        let name = Grade::ALL[index].name;
        let in_use = self.recipe.lut.as_deref().and_then(Grade::named);
        self.recipe.lut = match in_use {
            Some(grade) if grade.name == name => None,
            _ => Some(name.to_owned()),
        };
        self.request_render();
    }

    /// Puts preset `index` of the recipe file on the photo.
    fn pick(&mut self, index: usize) {
        self.recipe = self.recipes[index].clone();
        self.selected = Some(index);
        self.reset_nodes();
        self.request_render();
    }

    /// A new recipe starts with every node on and no selection shown.
    fn reset_nodes(&mut self) {
        self.nodes_off.clear();
        self.showing = None;
    }

    /// Whether node `index` is switched off here.
    fn node_is_off(&self, index: usize) -> bool {
        self.nodes_off.get(index).copied().unwrap_or(false)
    }

    /// Switches node `index` on or off.
    fn set_node_off(&mut self, index: usize, off: bool) {
        if self.nodes_off.len() <= index {
            self.nodes_off.resize(index + 1, false);
        }
        self.nodes_off[index] = off;
    }

    /// Shows node `index`'s selection in place of the picture, or the picture again if it
    /// is the one already shown.
    fn toggle_showing(&mut self, index: usize) {
        self.showing = (self.showing != Some(index)).then_some(index);
    }

    /// Switches the gallery's previews on or off. Either way a new set starts: switching
    /// off stops the worker rendering what is left and lets go of the pictures already made.
    fn set_previews(&mut self, on: bool) {
        self.show_previews = on;
        self.request_thumbs();
    }

    /// Takes a finished preview from the worker. One from an older set (another photo,
    /// another recipe file, or previews since switched off) is dropped.
    fn take_thumb(&mut self, ctx: &egui::Context, set: u64, tile: Tile, image: &Image) {
        if !is_current(set, self.thumb_set.load(Ordering::Relaxed)) {
            return;
        }
        let (place, name) = match tile {
            Tile::Simulation(index) => (
                self.simulation_thumbs.get_mut(index),
                format!("simulation-{index}"),
            ),
            Tile::Grade(index) => (self.grade_thumbs.get_mut(index), format!("grade-{index}")),
            Tile::Preset(index) => (self.thumbs.get_mut(index), format!("preset-{index}")),
        };
        if let Some(place) = place {
            *place = Some(ctx.load_texture(name, to_color_image(image), Default::default()));
        }
    }

    fn request_render(&mut self) {
        let Some(photo) = self.photo.clone() else {
            return;
        };
        let recipe = with_nodes_off(&self.recipe, &self.nodes_off);
        let grade = self.grade_of(&recipe);
        self.generation += 1;
        let _ = self.jobs.send(Job {
            generation: self.generation,
            photo,
            recipe,
            lut: self.lut.clone(),
            grade,
            mattes: self.mattes.clone(),
            show: self.showing,
        });
    }

    /// Renders the photo itself (not the preview) with the recipe on screen and writes it
    /// as a JPEG into a "Fuji2LR Photos" folder beside it, never replacing a file. The work
    /// is done apart from the window; the status line says how it ended.
    fn export_photo(&mut self, ctx: &egui::Context) {
        let Some(path) = self.photo_path.clone() else {
            self.status = "Open a photo to export.".into();
            return;
        };
        if self.exporting {
            return;
        }
        self.exporting = true;
        self.status = format!("Exporting {}…", file_name(&path));
        let recipe = with_nodes_off(&self.recipe, &self.nodes_off);
        let grade = self.grade_of(&recipe);
        let (lut, mattes) = (self.lut.clone(), self.mattes.clone());
        let (done, ctx) = (self.exported_tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let mattes = mattes.as_deref().cloned().unwrap_or_default();
            let result = export_photo(&path, &recipe, lut.as_deref(), grade.as_deref(), &mattes)
                .map_err(|e| format!("{e:#}"));
            let _ = done.send(result);
            ctx.request_repaint();
        });
    }

    /// Takes the end of an export.
    fn take_export(&mut self, result: Result<PathBuf, String>) {
        self.exporting = false;
        self.status = match result {
            Ok(path) => format!("Wrote {}", path.display()),
            Err(e) => format!("Couldn't export the photo: {e}"),
        };
    }

    /// Writes the recipe as a preset into a "Fuji2LR Presets" folder beside the photo, never
    /// replacing a file, so a photo's own Lightroom sidecar is safe whatever the recipe's name.
    fn export(&mut self) {
        let dir = self
            .photo_path
            .as_deref()
            .and_then(Path::parent)
            .or(self.recipe_file.as_deref().and_then(Path::parent))
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(PRESET_FOLDER);
        let xmp = fuji2lr::recipe_to_xmp(&self.recipe, "Fuji2LR", &PresetIds::random());
        self.status = match write_new_xmp(&xmp, &dir, &self.recipe.preset_name) {
            Ok(path) if self.lut.is_some() => format!(
                "Wrote {}, without the LUT: a Lightroom preset can't carry one, so it uses the {} profile.",
                path.display(),
                self.recipe.base_simulation
            ),
            Ok(path) if self.recipe.is_graded() => format!(
                "Wrote {}, without the colour grade or grading nodes: a Lightroom preset can't carry them.",
                path.display()
            ),
            Ok(path) => format!("Wrote {}", path.display()),
            Err(e) => format!("Couldn't write the preset: {e:#}"),
        };
    }

    fn controls(&mut self, ui: &mut egui::Ui) -> bool {
        let r = &mut self.recipe;
        let mut changed = false;
        let mut fetch = false;

        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut r.preset_name);
        });
        ui.separator();

        changed |= combo(
            ui,
            "Sensor",
            &mut r.sensor_generation,
            &[Sensor::XTransIII, Sensor::XTransIV, Sensor::XTransV],
            |s| s.name().into(),
        );
        changed |= combo(
            ui,
            "Dynamic range",
            &mut r.dynamic_range,
            &[
                DynamicRange::Dr100,
                DynamicRange::Dr200,
                DynamicRange::Dr400,
                DynamicRange::Auto,
            ],
            |d| match d {
                DynamicRange::Dr100 => "DR100".into(),
                DynamicRange::Dr200 => "DR200".into(),
                DynamicRange::Dr400 => "DR400".into(),
                DynamicRange::Auto => "Auto".into(),
            },
        );
        ui.label(
            egui::RichText::new(
                "Dynamic range changes raw exposure only; the preview shows tone and colour.",
            )
            .small()
            .weak(),
        );

        ui.separator();
        changed |= white_balance_controls(ui, &mut r.white_balance);

        ui.separator();
        ui.strong("Tone and colour");
        changed |= slider(ui, "Highlights", &mut r.tone_curve.highlights, -2, 4);
        changed |= slider(ui, "Shadows", &mut r.tone_curve.shadows, -2, 4);
        changed |= slider(ui, "Color", &mut r.color, -4, 4);
        changed |= slider(ui, "Clarity", &mut r.clarity, -5, 5);
        changed |= slider(ui, "Sharpness", &mut r.sharpness, -4, 4);
        changed |= slider(ui, "Noise reduction", &mut r.noise_reduction, -4, 4);

        ui.separator();
        ui.strong("Effects");
        let strengths = [Strength::Off, Strength::Weak, Strength::Strong];
        let strength_name = |s: &Strength| format!("{s:?}");
        changed |= combo(
            ui,
            "Grain",
            &mut r.grain_effect.roughness,
            &strengths,
            strength_name,
        );
        changed |= combo(
            ui,
            "Grain size",
            &mut r.grain_effect.size,
            &[GrainSize::Small, GrainSize::Large],
            |g| format!("{g:?}"),
        );
        changed |= combo(
            ui,
            "Color Chrome Effect",
            &mut r.color_chrome_effect,
            &strengths,
            strength_name,
        );
        changed |= combo(
            ui,
            "Color Chrome FX Blue",
            &mut r.color_chrome_fx_blue,
            &strengths,
            strength_name,
        );

        ui.separator();
        if !self.recipe.grade.nodes.is_empty() {
            ui.strong("Grading nodes");
            for index in 0..self.recipe.grade.nodes.len() {
                let label = node_label(index, &self.recipe.grade.nodes[index]);
                ui.horizontal(|ui| {
                    let mut on = !self.node_is_off(index);
                    if ui
                        .checkbox(&mut on, label)
                        .on_hover_text("Switch the node off to see the picture without it")
                        .changed()
                    {
                        self.set_node_off(index, !on);
                        changed = true;
                    }
                    let shown = self.showing == Some(index);
                    if ui
                        .selectable_label(shown, "Show")
                        .on_hover_text(
                            "Show what the node selects: white where it works, black where it doesn't",
                        )
                        .clicked()
                    {
                        self.toggle_showing(index);
                        changed = true;
                    }
                });
            }
            ui.label(
                egui::RichText::new(
                    "Set in the recipe file, under grade. They run in this order, before the colour grade.",
                )
                .small()
                .weak(),
            );
            // Nodes that select by the subject or depth wait for the analyst, and the
            // analyst for its models.
            let mattes = self.mattes.as_deref().cloned().unwrap_or_default();
            let waiting = self.recipe.grade.missing(&mattes.scene());
            if !waiting.is_empty() && self.photo.is_some() {
                let missing = self.models_missing();
                if waiting.iter().any(|plane| missing.contains(plane)) {
                    ui.label(format!(
                        "Nodes that select by {} are left out: the models that find them aren't here yet.",
                        waiting.join(" and ")
                    ));
                    let button = egui::Button::new("Fetch the models (71 MB)");
                    if ui.add_enabled(!self.fetching, button).clicked() {
                        fetch = true;
                    }
                } else {
                    ui.label(format!("Finding the {}…", waiting.join(" and ")));
                }
            }
            ui.separator();
        }
        if let Some(name) = self.recipe.lut.clone() {
            ui.horizontal(|ui| {
                ui.label(format!("Grade: {name}")).on_hover_text(
                    "The colour grade on this recipe. Lightroom presets can't carry it; Export leaves it out.",
                );
                if ui.button("Take off").clicked() {
                    self.recipe.lut = None;
                    changed = true;
                }
            });
        }
        if let Some(name) = self.lut_name.clone() {
            ui.horizontal(|ui| {
                ui.label(format!("LUT: {name} (preview only)")).on_hover_text(
                    "Lightroom presets can't carry a LUT; Export uses the simulation's profile.",
                );
                if ui.button("Use built-in look").clicked() {
                    self.lut = None;
                    self.lut_name = None;
                    changed = true;
                    self.request_thumbs();
                }
            });
        }
        if ui.button("Export Lightroom preset").clicked() {
            self.export();
        }
        let export_photo = egui::Button::new("Export photo");
        if ui
            .add_enabled(!self.exporting && self.photo_path.is_some(), export_photo)
            .on_hover_text(
                "Write the photo with this recipe, its nodes and its grade as a JPEG in a Fuji2LR Photos folder beside it",
            )
            .clicked()
        {
            self.export_photo(ui.ctx());
        }
        if fetch {
            self.fetch_models(ui.ctx());
        }
        changed
    }

    fn photo_view(&mut self, ui: &mut egui::Ui) {
        let (Some(rendered), Some(original)) = (&self.rendered, &self.original) else {
            ui.centered_and_justified(|ui| {
                ui.label(egui::RichText::new("Drop a photo here").size(22.0).weak());
            });
            return;
        };
        // Fit the photo to the space, centred, leaving a line for the hint below.
        let area = ui.available_rect_before_wrap();
        let room = egui::vec2(area.width(), (area.height() - 32.0).max(1.0));
        let size = rendered.resolution_vec2();
        let shown = size * (room.x / size.x).min(room.y / size.y);
        let rect = egui::Rect::from_center_size(
            egui::pos2(area.center().x, area.top() + room.y / 2.0),
            shown,
        );
        let response = ui.allocate_rect(
            egui::Rect::from_min_size(area.min, room),
            egui::Sense::click_and_drag(),
        );
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        let painter = ui.painter_at(rect);
        painter.image(rendered.id(), rect, uv, egui::Color32::WHITE);
        // Before on the left of the split, after on the right.
        if let Some(pos) = response.interact_pointer_pos() {
            self.split = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        }
        if self.split > 0.0 {
            let x = rect.left() + rect.width() * self.split;
            let left = egui::Rect::from_min_max(rect.min, egui::pos2(x, rect.bottom()));
            let left_uv =
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(self.split, 1.0));
            painter.image(original.id(), left, left_uv, egui::Color32::WHITE);
            painter.vline(
                x,
                rect.y_range(),
                egui::Stroke::new(2.0, egui::Color32::WHITE),
            );
        }
        ui.horizontal(|ui| {
            ui.label("Drag across the photo to compare with the original.");
            if ui.button("Reset").clicked() {
                self.split = 0.0;
            }
        });
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        for path in dropped {
            self.open(&path);
        }
        while let Ok((generation, image)) = self.results.try_recv() {
            // A render for an older request (another photo, an earlier setting) never shows.
            if is_current(generation, self.generation) {
                self.histogram_after = Some(Histogram::of(&image));
                self.rendered =
                    Some(ctx.load_texture("rendered", to_color_image(&image), Default::default()));
            }
        }
        while let Ok((set, tile, image)) = self.thumb_results.try_recv() {
            self.take_thumb(&ctx, set, tile, &image);
        }
        while let Ok((number, found)) = self.looked.try_recv() {
            self.take_look(number, found);
        }
        while let Ok(result) = self.fetched.try_recv() {
            self.take_fetch(result);
        }
        while let Ok(result) = self.exported.try_recv() {
            self.take_export(result);
        }
        // A let chain is fine here: the studio needs Rust 1.95 for egui anyway.
        if self.original.is_none()
            && let Some(photo) = &self.photo
        {
            self.histogram_before = Some(Histogram::of(photo));
            self.original =
                Some(ctx.load_texture("original", to_color_image(photo), Default::default()));
        }

        egui::Panel::left("controls")
            .resizable(false)
            .exact_size(320.0)
            .show(ui, |ui| {
                // The histogram keeps its place at the bottom; the controls scroll above it.
                egui::Panel::bottom("histogram").resizable(false).show(ui, |ui| {
                    ui.add_space(4.0);
                    if let (Some(before), Some(after)) =
                        (&self.histogram_before, &self.histogram_after)
                    {
                        if let Some(split) = histogram_view(ui, before, after, self.split) {
                            self.split = split;
                        }
                        ui.label(
                            egui::RichText::new(
                                "Red, green, blue and luminance. Drag across to compare with the original.",
                            )
                            .small()
                            .weak(),
                        );
                    } else {
                        ui.label(egui::RichText::new("Open a photo to see its histogram.").small().weak());
                    }
                    ui.add_space(4.0);
                });
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.heading("fuji2lr studio");
                    ui.add_space(4.0);
                    if self.controls(ui) {
                        self.request_render();
                    }
                });
            });
        egui::Panel::right("gallery")
            .resizable(false)
            .exact_size(GALLERY_WIDTH)
            .show(ui, |ui| self.gallery(ui));
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.label(&self.status);
        });
        egui::CentralPanel::default().show(ui, |ui| self.photo_view(ui));
    }
}

/// White balance: mode, an optional temperature, and the red/blue shift. Nothing changes
/// unless the user changes it; a recipe's temperature override survives being shown.
fn white_balance_controls(ui: &mut egui::Ui, wb: &mut WhiteBalance) -> bool {
    ui.strong("White balance");
    let mut changed = combo(
        ui,
        "Mode",
        &mut wb.mode,
        &[
            WhiteBalanceMode::Auto,
            WhiteBalanceMode::Daylight,
            WhiteBalanceMode::Shade,
            WhiteBalanceMode::Fluorescent1,
            WhiteBalanceMode::Fluorescent2,
            WhiteBalanceMode::Fluorescent3,
            WhiteBalanceMode::Incandescent,
            WhiteBalanceMode::Underwater,
            WhiteBalanceMode::Kelvin,
        ],
        |m| format!("{m:?}"),
    );
    // Kelvin needs a temperature: switching to it starts at 5500 K. Other modes may override
    // theirs with the checkbox.
    if changed && wb.mode == WhiteBalanceMode::Kelvin && wb.temperature.is_none() {
        wb.temperature = Some(5500);
    }
    let mut overriding = wb.temperature.is_some();
    if wb.mode != WhiteBalanceMode::Kelvin
        && ui.checkbox(&mut overriding, "Set temperature").changed()
    {
        wb.temperature = overriding.then_some(5500);
        changed = true;
    }
    if let Some(kelvin) = wb.temperature.as_mut() {
        changed |= ui
            .add(
                egui::Slider::new(kelvin, 2500..=10000)
                    .text("Kelvin")
                    .step_by(50.0),
            )
            .changed();
    }
    changed |= slider(ui, "Red shift", &mut wb.shift_red, -9, 9);
    changed |= slider(ui, "Blue shift", &mut wb.shift_blue, -9, 9);
    changed
}

/// How many pixels of a photo have each level, 0 to 255, in four channels: red, green, blue
/// and luminance, in that order.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Histogram {
    channels: [[u32; 256]; 4],
}

impl Histogram {
    fn of(image: &Image) -> Self {
        let mut channels = [[0u32; 256]; 4];
        for &[r, g, b] in image.to_rgb8().as_chunks::<3>().0 {
            channels[0][r as usize] += 1;
            channels[1][g as usize] += 1;
            channels[2][b as usize] += 1;
            // Rec. 709 luminance of the picture as shown.
            let luma = 0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32;
            channels[3][(luma.round() as usize).min(255)] += 1;
        }
        Self { channels }
    }

    /// The tallest count, leaving out pure black and pure white: clipped pixels pile up
    /// there and would flatten everything between.
    fn peak(&self) -> u32 {
        self.channels
            .iter()
            .flat_map(|channel| channel[1..255].iter().copied())
            .max()
            .unwrap_or(0)
    }
}

/// The levels to draw for a split from 0 (all after) to 1 (all before): the original's
/// counts for the levels left of the split, the recipe's for the rest. The same rule as
/// the photo, so the two read alike.
fn split_levels(before: &Histogram, after: &Histogram, split: f32) -> Histogram {
    let edge = (split.clamp(0.0, 1.0) * 256.0).round() as usize;
    let mut channels = after.channels;
    for (channel, original) in channels.iter_mut().zip(&before.channels) {
        channel[..edge].copy_from_slice(&original[..edge]);
    }
    Histogram { channels }
}

/// Draws the histogram and returns a new split when the user drags across it.
fn histogram_view(
    ui: &mut egui::Ui,
    before: &Histogram,
    after: &Histogram,
    split: f32,
) -> Option<f32> {
    let size = egui::vec2(ui.available_width(), HISTOGRAM_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    // Black, as on a camera, so the colours read the same in a light or a dark window.
    painter.rect_filled(rect, 4.0, egui::Color32::BLACK);

    // One scale for both, so the two sides of the split can be compared.
    let peak = before.peak().max(after.peak()).max(1) as f32;
    let shown = split_levels(before, after, split);
    // Luminance first, so the colours sit on top of it.
    let colours = [
        (3, egui::Color32::from_rgba_unmultiplied(200, 200, 200, 70)),
        (0, egui::Color32::from_rgba_unmultiplied(235, 70, 70, 120)),
        (1, egui::Color32::from_rgba_unmultiplied(70, 200, 90, 120)),
        (2, egui::Color32::from_rgba_unmultiplied(80, 130, 245, 120)),
    ];
    let bar = rect.width() / 256.0;
    for (channel, colour) in colours {
        for (level, count) in shown.channels[channel].iter().enumerate() {
            let height = (*count as f32 / peak).min(1.0) * rect.height();
            if height <= 0.0 {
                continue;
            }
            let left = rect.left() + level as f32 * bar;
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, rect.bottom() - height),
                    egui::pos2(left + bar, rect.bottom()),
                ),
                0.0,
                colour,
            );
        }
    }
    if split > 0.0 {
        painter.vline(
            rect.left() + rect.width() * split,
            rect.y_range(),
            egui::Stroke::new(2.0, egui::Color32::WHITE),
        );
    }
    response
        .interact_pointer_pos()
        .map(|pos| ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0))
}

/// Draws the presets and returns the one clicked, if any.
///
/// With previews: two to a row, each a small picture of the open photo with the preset's
/// name under it. A preset whose picture is not ready yet, or with no photo open, shows an
/// empty frame of the same size, so nothing moves when the pictures arrive. Without
/// previews: a plain list of names. The preset on screen is marked either way, by its
/// place in the file (`selected`), so a renamed preset or two of one name mark only one.
fn preset_gallery(
    ui: &mut egui::Ui,
    id: &str,
    names: &[&str],
    thumbs: &[Option<egui::TextureHandle>],
    selected: Option<usize>,
    previews: bool,
) -> Option<usize> {
    let mut picked = None;
    if !previews {
        for (index, name) in names.iter().enumerate() {
            if ui
                .selectable_label(selected == Some(index), *name)
                .clicked()
            {
                picked = Some(index);
            }
        }
        return picked;
    }
    let spacing = ui.spacing().item_spacing.x;
    let cell = ((ui.available_width() - spacing * (GALLERY_COLUMNS as f32 - 1.0))
        / GALLERY_COLUMNS as f32)
        .max(40.0);
    // Every frame is 3:2, the shape of the camera's photos; a taller picture is fitted inside.
    let frame = egui::vec2(cell, cell * 2.0 / 3.0);
    egui::Grid::new(id)
        .num_columns(GALLERY_COLUMNS)
        .spacing([spacing, 10.0])
        .show(ui, |ui| {
            for (index, name) in names.iter().enumerate() {
                let selected = selected == Some(index);
                ui.vertical(|ui| {
                    ui.set_width(cell);
                    let (rect, response) = ui.allocate_exact_size(frame, egui::Sense::click());
                    let response = response.on_hover_text(*name);
                    ui.painter()
                        .rect_filled(rect, 4.0, ui.visuals().extreme_bg_color);
                    if let Some(texture) = thumbs.get(index).and_then(Option::as_ref) {
                        let size = texture.resolution_vec2();
                        let shown = size * (rect.width() / size.x).min(rect.height() / size.y);
                        let uv =
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                        ui.painter().image(
                            texture.id(),
                            egui::Rect::from_center_size(rect.center(), shown),
                            uv,
                            egui::Color32::WHITE,
                        );
                    }
                    if selected {
                        ui.painter().rect_stroke(
                            rect,
                            4.0,
                            egui::Stroke::new(2.0, ui.visuals().selection.bg_fill),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let label = ui.add(
                        egui::Label::new(egui::RichText::new(*name).small())
                            .truncate()
                            .sense(egui::Sense::click()),
                    );
                    if response.clicked() || label.clicked() {
                        picked = Some(index);
                    }
                });
                if (index + 1) % GALLERY_COLUMNS == 0 {
                    ui.end_row();
                }
            }
        });
    picked
}

/// The recipe with the nodes marked in `off` (by place) switched off: they keep their place
/// in the stack, so a node that only marks a place for the next still does, but change
/// nothing themselves.
fn with_nodes_off(recipe: &Recipe, off: &[bool]) -> Recipe {
    let mut recipe = recipe.clone();
    for (node, off) in recipe.grade.nodes.iter_mut().zip(off) {
        if *off {
            node.mix = 0.0;
        }
    }
    recipe
}

/// Renders the photo at `path` with a recipe and writes it as a JPEG beside it, in a
/// "Fuji2LR Photos" folder, named for the photo and the recipe. Never replaces a file.
fn export_photo(
    path: &Path,
    recipe: &Recipe,
    lut: Option<&Lut3d>,
    grade: Option<&Lut3d>,
    mattes: &Mattes,
) -> anyhow::Result<PathBuf> {
    let photo = Image::open(path)?.downscaled(EXPORT_SIDE);
    let rendered = render_recipe(&photo, recipe, lut, grade, &mattes.scene());
    let mut encoded = std::io::Cursor::new(Vec::new());
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, EXPORT_QUALITY);
    rendered.to_rgb_image().write_with_encoder(encoder)?;
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(PHOTO_FOLDER);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "photo".into());
    let name = format!("{stem} - {}", recipe.preset_name);
    write_new_file(&encoded.into_inner(), &dir, &name, "jpg")
}

/// A node's line in the controls: its place, its name, and what it works on.
fn node_label(index: usize, node: &fuji2lr::tools::Node) -> String {
    let name = if node.name.is_empty() {
        "Unnamed"
    } else {
        &node.name
    };
    let reach = if node.select.is_everything() {
        "whole picture"
    } else {
        "selection"
    };
    format!("{}. {name} ({reach})", index + 1)
}

/// Whether a finished render is for the newest request.
fn is_current(generation: u64, newest: u64) -> bool {
    generation == newest
}

fn combo<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    options: &[T],
    name: impl Fn(&T) -> String,
) -> bool {
    let mut changed = false;
    egui::ComboBox::from_label(label)
        .selected_text(name(value))
        .width(170.0)
        .show_ui(ui, |ui| {
            for option in options {
                if ui.selectable_label(option == value, name(option)).clicked() && option != value {
                    *value = *option;
                    changed = true;
                }
            }
        });
    changed
}

fn slider(ui: &mut egui::Ui, label: &str, value: &mut i64, min: i64, max: i64) -> bool {
    ui.add(egui::Slider::new(value, min..=max).text(label))
        .changed()
}

fn to_color_image(image: &Image) -> egui::ColorImage {
    egui::ColorImage::from_rgb([image.width, image.height], &image.to_rgb8())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showing_the_controls_keeps_a_temperature_override() {
        let mut wb = WhiteBalance {
            mode: WhiteBalanceMode::Daylight,
            temperature: Some(6200),
            shift_red: 1,
            shift_blue: -2,
        };
        let before = wb.clone();
        let mut changed = true;
        egui::__run_test_ui(|ui| changed = white_balance_controls(ui, &mut wb));
        assert!(!changed, "drawing alone changes nothing");
        assert_eq!(wb.temperature, before.temperature);
        assert_eq!(
            (wb.mode, wb.shift_red, wb.shift_blue),
            (before.mode, before.shift_red, before.shift_blue)
        );

        let mut plain = WhiteBalance {
            mode: WhiteBalanceMode::Shade,
            ..Default::default()
        };
        egui::__run_test_ui(|ui| changed = white_balance_controls(ui, &mut plain));
        assert!(!changed);
        assert_eq!(plain.temperature, None, "no override appears by itself");
    }

    #[test]
    fn exporting_a_shown_override_keeps_it() {
        let mut recipe = Recipe::new("Warm", Simulation::Provia);
        recipe.white_balance = WhiteBalance {
            mode: WhiteBalanceMode::Daylight,
            temperature: Some(6200),
            ..Default::default()
        };
        egui::__run_test_ui(|ui| {
            white_balance_controls(ui, &mut recipe.white_balance);
        });
        let xmp = fuji2lr::recipe_to_xmp(&recipe, "Fuji2LR", &PresetIds::random());
        assert!(xmp.contains("6200"), "{xmp}");
    }

    #[test]
    fn drawing_the_gallery_picks_nothing_with_or_without_previews() {
        let names = ["Kodachrome 64", "Classic Negative", "Acros"];
        // No photo is open, so no preview is ready: the frames are drawn empty.
        let thumbs = vec![None; names.len()];
        for previews in [true, false] {
            let mut picked = Some(0);
            egui::__run_test_ui(|ui| {
                picked = preset_gallery(ui, "t", &names, &thumbs, Some(2), previews);
            });
            assert_eq!(picked, None, "previews: {previews}");
        }
        // Fewer previews than names (a set still arriving) draws without a panic too.
        egui::__run_test_ui(|ui| {
            preset_gallery(ui, "t", &names, &[], None, true);
        });
    }

    #[test]
    fn a_new_photo_starts_a_new_set_of_previews_and_drops_the_old() {
        let mut studio = Studio::new(egui::Context::default());
        studio.recipes = vec![
            Recipe::new("One", Simulation::Provia),
            Recipe::new("Two", Simulation::Velvia),
        ];
        // No photo yet: there is a place for each preset and nothing to render.
        studio.request_thumbs();
        assert_eq!(studio.thumbs.len(), 2);
        let first = studio.thumb_set.load(Ordering::Relaxed);

        studio.thumb_photo = Some(Arc::new(Image::new(3, 2, vec![[0.5; 3]; 6])));
        studio.request_thumbs();
        let second = studio.thumb_set.load(Ordering::Relaxed);
        assert!(!is_current(first, second), "the earlier set is out of date");

        // A preview arrives for every film simulation, every colour grade and both presets,
        // each once.
        let mut seen = Vec::new();
        for _ in 0..Simulation::ALL.len() + Grade::ALL.len() + 2 {
            let (set, index, image) = studio
                .thumb_results
                .recv_timeout(std::time::Duration::from_secs(20))
                .expect("a preview is rendered");
            assert_eq!(set, second);
            assert_eq!((image.width, image.height), (3, 2));
            seen.push(index);
        }
        for index in 0..Simulation::ALL.len() {
            assert_eq!(
                seen.iter()
                    .filter(|&&t| t == Tile::Simulation(index))
                    .count(),
                1
            );
        }
        for index in 0..Grade::ALL.len() {
            assert_eq!(seen.iter().filter(|&&t| t == Tile::Grade(index)).count(), 1);
        }
        for index in 0..2 {
            assert_eq!(
                seen.iter().filter(|&&t| t == Tile::Preset(index)).count(),
                1
            );
        }

        // With previews switched off nothing is rendered.
        studio.show_previews = false;
        studio.request_thumbs();
        assert!(
            studio
                .thumb_results
                .recv_timeout(std::time::Duration::from_millis(300))
                .is_err()
        );
    }

    #[test]
    fn switching_previews_off_drops_the_work_outstanding() {
        let ctx = egui::Context::default();
        let mut studio = Studio::new(ctx.clone());
        studio.recipes = vec![Recipe::new("One", Simulation::Provia)];
        studio.thumb_photo = Some(Arc::new(Image::new(3, 2, vec![[0.5; 3]; 6])));
        studio.request_thumbs();
        let asked = studio.thumb_set.load(Ordering::Relaxed);

        // Switched off before the preview arrives: a new set starts and nothing is kept.
        studio.set_previews(false);
        assert!(!is_current(asked, studio.thumb_set.load(Ordering::Relaxed)));
        let late = Image::new(3, 2, vec![[0.5; 3]; 6]);
        studio.take_thumb(&ctx, asked, Tile::Preset(0), &late);
        studio.take_thumb(&ctx, asked, Tile::Simulation(0), &late);
        assert!(
            studio.thumbs[0].is_none(),
            "a late preview is not shown or kept"
        );
        assert!(studio.simulation_thumbs[0].is_none());

        // Switched back on, the previews are asked for again and the new one is taken.
        studio.set_previews(true);
        let again = studio.thumb_set.load(Ordering::Relaxed);
        studio.take_thumb(&ctx, again, Tile::Preset(0), &late);
        studio.take_thumb(&ctx, again, Tile::Simulation(3), &late);
        assert!(studio.thumbs[0].is_some());
        assert!(studio.simulation_thumbs[3].is_some() && studio.simulation_thumbs[0].is_none());
        // One for a preset that is no longer there is ignored.
        studio.take_thumb(&ctx, again, Tile::Preset(5), &late);
        studio.take_thumb(&ctx, again, Tile::Simulation(99), &late);
    }

    #[test]
    fn the_selection_follows_the_preset_not_its_name() {
        let mut studio = Studio::new(egui::Context::default());
        studio.recipes = vec![
            Recipe::new("A", Simulation::Provia),
            Recipe::new("B", Simulation::Velvia),
            Recipe::new("B", Simulation::Acros),
        ];
        studio.pick(0);
        // Renaming the recipe on screen to another preset's name selects nothing new.
        studio.recipe.preset_name = "B".into();
        assert_eq!(studio.selected, Some(0));
        assert_eq!(studio.recipe.base_simulation, Simulation::Provia);

        // The second of two presets with one name is the one picked and the one marked.
        studio.pick(2);
        assert_eq!(studio.selected, Some(2));
        assert_eq!(studio.recipe.base_simulation, Simulation::Acros);
    }

    #[test]
    fn a_histogram_counts_each_channel_and_luminance() {
        // Two pixels: pure red, and mid grey.
        let image = Image::from_rgb8(2, 1, &[255, 0, 0, 128, 128, 128]);
        let histogram = Histogram::of(&image);
        let [red, green, blue, luma] = &histogram.channels;
        assert_eq!((red[255], red[128]), (1, 1));
        assert_eq!((green[0], green[128]), (1, 1));
        assert_eq!((blue[0], blue[128]), (1, 1));
        // Red alone is 0.2126 of full brightness: level 54. Grey keeps its level.
        assert_eq!((luma[54], luma[128]), (1, 1));
        for channel in &histogram.channels {
            assert_eq!(
                channel.iter().sum::<u32>(),
                2,
                "every pixel is counted once"
            );
        }
        // Clipped pixels are left out of the scale: red's 255 and the zeros don't count.
        assert_eq!(histogram.peak(), 1);
    }

    #[test]
    fn the_split_shows_the_original_on_its_left_and_the_recipe_on_its_right() {
        let before = Histogram {
            channels: [[1; 256]; 4],
        };
        let after = Histogram {
            channels: [[9; 256]; 4],
        };
        assert_eq!(split_levels(&before, &after, 0.0), after, "all after");
        assert_eq!(split_levels(&before, &after, 1.0), before, "all before");
        let half = split_levels(&before, &after, 0.5);
        for channel in &half.channels {
            assert!(channel[..128].iter().all(|&count| count == 1));
            assert!(channel[128..].iter().all(|&count| count == 9));
        }
        // A split outside 0 to 1 is held to it.
        assert_eq!(split_levels(&before, &after, 7.0), before);
    }

    #[test]
    fn drawing_the_histogram_moves_nothing() {
        let before = Histogram {
            channels: [[3; 256]; 4],
        };
        let after = Histogram {
            channels: [[0; 256]; 4],
        };
        let mut moved = Some(0.5);
        egui::__run_test_ui(|ui| moved = histogram_view(ui, &before, &after, 0.3));
        assert_eq!(moved, None);
    }

    #[test]
    fn picking_a_film_simulation_changes_the_film_and_keeps_the_rest() {
        let mut studio = Studio::new(egui::Context::default());
        studio.recipes = vec![Recipe::new("Warm", Simulation::Provia)];
        studio.pick(0);
        studio.recipe.color = 3;
        studio.recipe.tone_curve.highlights = -1;

        let velvia = Simulation::ALL
            .iter()
            .position(|&s| s == Simulation::Velvia)
            .unwrap();
        studio.pick_simulation(velvia);
        assert_eq!(studio.recipe.base_simulation, Simulation::Velvia);
        assert_eq!(
            (studio.recipe.color, studio.recipe.tone_curve.highlights),
            (3, -1)
        );
        assert_eq!(studio.recipe.preset_name, "Warm");
        // The preset it started from stays the one marked in the presets section.
        assert_eq!(studio.selected, Some(0));
        // There is a place for every simulation's preview from the start.
        assert_eq!(studio.simulation_thumbs.len(), Simulation::ALL.len());
    }

    #[test]
    fn picking_a_grade_puts_it_on_the_recipe_and_picking_it_again_takes_it_off() {
        let mut studio = Studio::new(egui::Context::default());
        studio.recipe.color = 2;
        studio.pick_grade(0);
        assert_eq!(studio.recipe.lut.as_deref(), Some(Grade::ALL[0].name));
        assert_eq!(studio.recipe.color, 2, "the other settings stay");
        studio.pick_grade(1);
        assert_eq!(studio.recipe.lut.as_deref(), Some(Grade::ALL[1].name));
        studio.pick_grade(1);
        assert_eq!(studio.recipe.lut, None);
    }

    #[test]
    fn a_recipes_grade_is_found_and_a_missing_one_is_told() {
        let mut studio = Studio::new(egui::Context::default());
        let mut recipe = Recipe::new("Graded", Simulation::Eterna);
        assert!(studio.grade_of(&recipe).is_none(), "no grade named");
        recipe.lut = Some("Print Film".into());
        assert!(studio.grade_of(&recipe).is_some());
        recipe.lut = Some("nowhere.cube".into());
        assert!(studio.grade_of(&recipe).is_none());
        assert!(studio.status.contains("nowhere.cube"), "{}", studio.status);
    }

    #[test]
    fn what_the_analyst_finds_is_kept_for_the_open_photo_only() {
        use fuji2lr::tools::Plane;
        let mut studio = Studio::new(egui::Context::default());
        let found = || Mattes {
            subject: Some(Plane::filled(2, 2, 1.0)),
            depth: None,
        };
        studio.look_at(Arc::new(Image::new(2, 2, vec![[0.5; 3]; 4])));
        let first = studio.photo_number;
        studio.look_at(Arc::new(Image::new(2, 2, vec![[0.2; 3]; 4])));
        // An answer about the photo opened before is dropped.
        studio.take_look(first, Ok(found()));
        assert!(studio.mattes.is_none());
        // Nothing found (no models) leaves nothing, and is no error.
        studio.take_look(studio.photo_number, Ok(Mattes::default()));
        assert!(studio.mattes.is_none());
        studio.take_look(studio.photo_number, Ok(found()));
        assert_eq!(studio.mattes.as_deref(), Some(&found()));
        // A new photo starts again from nothing.
        studio.look_at(Arc::new(Image::new(2, 2, vec![[0.9; 3]; 4])));
        assert!(studio.mattes.is_none());
        studio.take_look(studio.photo_number, Err("no network".into()));
        assert!(studio.status.contains("no network"), "{}", studio.status);

        studio.fetching = true;
        studio.take_fetch(Err("offline".into()));
        assert!(!studio.fetching && studio.status.contains("offline"));
    }

    #[test]
    fn switching_a_node_off_keeps_its_place_and_a_new_recipe_starts_afresh() {
        use fuji2lr::tools::{Correction, Node};
        let node = |saturation| Node {
            correction: Correction {
                saturation,
                ..Correction::default()
            },
            ..Node::default()
        };
        let mut graded = Recipe::new("Graded", Simulation::Provia);
        graded.grade.nodes = vec![node(0.5), node(1.5)];
        let mut studio = Studio::new(egui::Context::default());
        studio.recipes = vec![graded.clone(), Recipe::new("Plain", Simulation::Provia)];
        studio.pick(0);
        assert!(!studio.node_is_off(0) && !studio.node_is_off(7));

        studio.set_node_off(1, true);
        assert!(studio.node_is_off(1) && !studio.node_is_off(0));
        let rendered = with_nodes_off(&studio.recipe, &studio.nodes_off);
        assert_eq!(rendered.grade.nodes.len(), 2, "the stack keeps its shape");
        assert!(!rendered.grade.nodes[0].is_neutral() && rendered.grade.nodes[1].is_neutral());
        assert_eq!(
            studio.recipe.grade.nodes[1].mix, 1.0,
            "the recipe is untouched"
        );

        studio.toggle_showing(0);
        assert_eq!(studio.showing, Some(0));
        studio.toggle_showing(1);
        assert_eq!(studio.showing, Some(1));
        studio.toggle_showing(1);
        assert_eq!(studio.showing, None, "clicking it again shows the picture");

        // Another preset: nothing is off and nothing is shown.
        studio.toggle_showing(0);
        studio.pick(1);
        assert!(!studio.node_is_off(1) && studio.showing.is_none());
    }

    #[test]
    fn a_photo_is_exported_beside_itself_and_never_over_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let photo = dir.path().join("DSCF0001.png");
        image::RgbImage::from_pixel(6, 4, image::Rgb([200, 60, 50]))
            .save(&photo)
            .unwrap();
        let mut recipe = Recipe::new("Red/Thread", Simulation::Provia);
        recipe.grade.nodes = vec![fuji2lr::tools::Node {
            correction: fuji2lr::tools::Correction {
                saturation: 0.0,
                ..Default::default()
            },
            ..Default::default()
        }];
        let first = export_photo(&photo, &recipe, None, None, &Mattes::default()).unwrap();
        assert_eq!(
            first,
            dir.path()
                .join(PHOTO_FOLDER)
                .join("DSCF0001 - Red_Thread.jpg")
        );
        let written = image::open(&first).unwrap().to_rgb8();
        assert_eq!((written.width(), written.height()), (6, 4));
        let pixel = written.get_pixel(2, 2);
        assert!(pixel[0].abs_diff(pixel[2]) < 12, "the node ran: {pixel:?}");
        // Again: a second file, and the first is as it was.
        let second = export_photo(&photo, &recipe, None, None, &Mattes::default()).unwrap();
        assert!(
            second.ends_with("DSCF0001 - Red_Thread 2.jpg"),
            "{second:?}"
        );
        assert!(first.is_file() && photo.is_file());
        assert!(
            export_photo(
                &dir.path().join("none.jpg"),
                &recipe,
                None,
                None,
                &Mattes::default()
            )
            .is_err()
        );

        let mut studio = Studio::new(egui::Context::default());
        studio.exporting = true;
        studio.take_export(Ok(first.clone()));
        assert!(!studio.exporting && studio.status.contains("DSCF0001 - Red_Thread.jpg"));
        studio.take_export(Err("disk full".into()));
        assert!(studio.status.contains("disk full"));
    }

    #[test]
    fn a_node_is_listed_with_its_place_and_reach() {
        use fuji2lr::tools::{Band, Key, Node, Selection};
        let mut node = Node::default();
        assert_eq!(node_label(0, &node), "1. Unnamed (whole picture)");
        node.name = "Shadows".into();
        node.select = Selection {
            key: Key {
                luminance: Some(Band {
                    low: 0.0,
                    high: 0.3,
                    soft: 0.1,
                }),
                ..Key::default()
            },
            ..Selection::default()
        };
        assert_eq!(node_label(2, &node), "3. Shadows (selection)");
    }

    #[test]
    fn only_the_newest_render_is_shown() {
        // Photo A's render (1) finishing after photo B was asked for (2) is dropped.
        assert!(!is_current(1, 2));
        assert!(is_current(2, 2));
    }
}
