use crate::{
    Engine, Tile,
    model::Scene,
    store::{self, Page},
};
use anyhow::{Result, ensure};
use slint::{Model, ModelRc, VecModel};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};
use url::Url;
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOW},
    core::{HSTRING, w},
};

enum Event {
    List(usize, Url, Result<Page>),
    Picture(usize, usize, Vec<u8>),
    Installed(Result<Scene>),
}
pub struct Shop {
    page: Option<Page>,
    history: Vec<Url>,
    pending: std::collections::HashSet<usize>,
    loaded: std::collections::HashSet<usize>,
    workers: usize,
    window: (usize, usize),
    tx: Sender<Event>,
    rx: Receiver<Event>,
    generation: Arc<AtomicUsize>,
    tiles: Rc<VecModel<Tile>>,
    source: usize,
    category: usize,
}
impl Default for Shop {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            page: None,
            history: vec![],
            pending: Default::default(),
            loaded: Default::default(),
            workers: 0,
            window: (0, 0),
            tx,
            rx,
            generation: Arc::default(),
            tiles: Rc::default(),
            source: 3,
            category: 0,
        }
    }
}
impl Shop {
    pub fn clear(&mut self, ui: &Engine) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pending.clear();
        self.loaded.clear();
        self.history.clear();
        self.window = (0, 0);
        ui.set_shop_goal(0.);
        ui.set_shop_fetching(false);
        ui.set_shop_retry(false);
        ui.set_shop_more(false);
        self.tiles.set_vec(vec![]);
        self.page = None;
        ui.set_goods(ModelRc::default());
    }
    pub fn command(&mut self, ui: &Engine, key: &str, i: usize) -> Result<()> {
        match key {
            "shop-open" | "workshop" => {
                let url = if key == "workshop" {
                    store::WORKSHOP
                } else {
                    self.page
                        .as_ref()
                        .and_then(|p| p.items.get(i))
                        .ok_or_else(|| anyhow::anyhow!("Обои не выбраны"))?
                        .page
                        .as_str()
                };
                let result = unsafe {
                    ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOW)
                };
                ensure!(result.0 as usize > 32, "Не удалось открыть браузер");
                return Ok(());
            }
            _ if ui.get_shop_busy() => return Ok(()),
            "shop-install" => {
                if let Some(item) = self.page.as_ref().and_then(|p| p.items.get(i)).cloned() {
                    let tx = self.tx.clone();
                    ui.set_shop_busy(true);
                    ui.set_shop_info(format!("Скачиваю  ·  {}", item.title).into());
                    let ultra = ui.get_ultra();
                    thread::spawn(move || {
                        let _ = tx.send(Event::Installed(store::install(&item, ultra)));
                    });
                }
                return Ok(());
            }
            "shop-next" => {
                ui.set_shop_retry(false);
                self.more(ui);
                return Ok(());
            }
            "shop-source" if i < store::START.len() => {
                self.source = i;
                self.category = 0;
                ui.set_shop_query("".into());
            }
            "shop-category" if i < store::VS_FILTERS.len() => {
                self.source = 3;
                self.category = i;
                ui.set_shop_query("".into());
            }
            "shop-search" => {
                let text = ui.get_shop_query();
                let query = text.trim();
                ensure!(query.chars().count() <= 96, "Слишком длинный запрос");
                ui.set_shop_query(query.into());
                if !query.is_empty() {
                    self.category = 0;
                    if self.source != 3 {
                        self.source = 0;
                    }
                }
            }
            _ => {}
        }
        let url = store::listing(self.source, self.category, &ui.get_shop_query())?;
        self.clear(ui);
        ui.set_shop_busy(true);
        ui.set_shop_source(self.source as i32);
        ui.set_shop_category(self.category as i32);
        ui.set_shop_info("Получаю каталог…".into());
        self.fetch(ui, url);
        Ok(())
    }
    fn fetch(&self, ui: &Engine, url: Url) {
        ui.set_shop_fetching(true);
        let id = self.generation.load(Ordering::Relaxed);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = store::catalog(url.clone());
            let _ = tx.send(Event::List(id, url, res));
        });
    }
    fn more(&self, ui: &Engine) {
        if !ui.get_shop_fetching()
            && !ui.get_shop_retry()
            && !ui.get_shop_busy()
            && let Some(next) = self.page.as_ref().and_then(|p| p.next.clone())
        {
            self.fetch(ui, next)
        }
    }
    fn pictures(&mut self, ui: &Engine) {
        let Some(p) = &self.page else { return };
        let first = ui.get_shop_first() as usize;
        let end = ui.get_shop_end() as usize;
        let range = (first.saturating_sub(12), (end + 18).min(p.items.len()));
        if range != self.window {
            self.window = range;
            self.pending.retain(|i| *i >= range.0 && *i < range.1);
            self.loaded.retain(|i| {
                if *i >= range.0 && *i < range.1 {
                    return true;
                }
                if let Some(mut tile) = self.tiles.row_data(*i) {
                    tile.image = Default::default();
                    self.tiles.set_row_data(*i, tile);
                }
                false
            });
        }
        if self.workers >= 8 {
            return;
        }
        for j in (first..range.1).chain((range.0..first.min(range.1)).rev()) {
            if self.workers >= 8 {
                break;
            }
            if !self.pending.insert(j) {
                continue;
            }
            let item = p.items[j].clone();
            let id = self.generation.load(Ordering::Relaxed);
            let tx = self.tx.clone();
            self.workers += 1;
            thread::spawn(move || {
                let _ = tx.send(Event::Picture(
                    id,
                    j,
                    store::cover(&item).unwrap_or_default(),
                ));
            });
        }
    }
    pub fn tick(&mut self, ui: &Engine) -> Option<Result<Scene>> {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::List(id, url, res) => {
                    if id != self.generation.load(Ordering::Relaxed) {
                        continue;
                    }
                    ui.set_shop_fetching(false);
                    if self.page.is_none() {
                        ui.set_shop_busy(false)
                    }
                    if ui.get_page() != 4 {
                        continue;
                    }
                    let mut p = match res {
                        Ok(p) => p,
                        Err(e) => {
                            ui.set_shop_retry(self.page.is_some());
                            ui.set_shop_info(e.to_string().into());
                            continue;
                        }
                    };
                    self.history.push(url);
                    p.next = p.next.filter(|u| !self.history.contains(u));
                    if let Some(old) = &self.page {
                        p.items
                            .retain(|item| !old.items.iter().any(|o| o.page == item.page));
                    }
                    if !ui.get_shop_busy() {
                        ui.set_shop_info(
                            if p.mirror {
                                "VSTHEMES  ·  Лента Telegram"
                            } else if self.source == 3 {
                                "VSTHEMES  ·  ZIP распакуется автоматически"
                            } else {
                                "MotionBGs  ·  Видео MP4"
                            }
                            .into(),
                        );
                    }
                    if p.items.is_empty() {
                        p.next = None;
                    }
                    ui.set_shop_more(p.next.is_some());
                    for item in &p.items {
                        self.tiles.push(Tile {
                            title: item.title.as_str().into(),
                            active: item.uhd,
                            ..Default::default()
                        });
                    }
                    if let Some(old) = &mut self.page {
                        old.items.append(&mut p.items);
                        old.next = p.next;
                    } else {
                        ui.set_goods(self.tiles.clone().into());
                        self.page = Some(p);
                    }
                }
                Event::Picture(id, j, bytes) => {
                    self.workers -= 1;
                    if id != self.generation.load(Ordering::Relaxed)
                        || bytes.is_empty()
                        || !self.pending.contains(&j)
                    {
                        continue;
                    }
                    if let Some(mut tile) = self.tiles.row_data(j) {
                        self.loaded.insert(j);
                        tile.image = crate::app::image(&bytes, 480, 270);
                        self.tiles.set_row_data(j, tile);
                    }
                }
                Event::Installed(res) => {
                    ui.set_shop_busy(false);
                    ui.set_shop_info(
                        match &res {
                            Ok(s) => s.name.clone(),
                            Err(e) => format!("{e:#}"),
                        }
                        .into(),
                    );
                    return Some(res);
                }
            }
        }
        if ui.get_page() == 4 {
            self.pictures(ui);
            if ui.get_shop_end() as usize + 12 >= self.tiles.row_count() {
                self.more(ui)
            }
        }
        None
    }
}
