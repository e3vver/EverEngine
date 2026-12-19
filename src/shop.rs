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
    List(Result<Page>),
    Picture(usize, usize, Vec<u8>),
    Installed(Result<Scene>),
}
pub struct Shop {
    page: Option<Page>,
    history: Vec<Url>,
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
                if let Some(next) = self.page.as_ref().and_then(|p| p.next.clone()) {
                    self.history.push(next);
                } else {
                    return Ok(());
                }
            }
            "shop-prev" if self.history.len() > 1 => {
                self.history.pop();
            }
            "shop-source" if i < store::START.len() => {
                self.source = i;
                self.category = 0;
                ui.set_shop_query("".into());
                self.history.clear();
            }
            "shop-category" if i < store::VS_FILTERS.len() => {
                self.source = 3;
                self.category = i;
                ui.set_shop_query("".into());
                self.history.clear();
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
                self.history.clear();
            }
            _ => {}
        }
        if self.history.is_empty() {
            self.history.push(store::listing(
                self.source,
                self.category,
                &ui.get_shop_query(),
            )?);
        }
        self.clear(ui);
        ui.set_shop_busy(true);
        ui.set_shop_more(false);
        ui.set_shop_source(self.source as i32);
        ui.set_shop_category(self.category as i32);
        ui.set_shop_number(self.history.len() as i32);
        ui.set_shop_info("Получаю каталог…".into());
        let url = self.history.last().unwrap().clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let _ = tx.send(Event::List(store::catalog(url)));
        });
        Ok(())
    }
    pub fn tick(&mut self, ui: &Engine) -> Option<Result<Scene>> {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::List(res) => {
                    ui.set_shop_busy(false);
                    if ui.get_page() != 4 {
                        continue;
                    }
                    let p = match res {
                        Ok(p) => p,
                        Err(e) => {
                            ui.set_shop_info(e.to_string().into());
                            continue;
                        }
                    };
                    ui.set_shop_info(
                        if p.mirror {
                            "VSTHEMES  ·  Лента Telegram, скачивание с сайта"
                        } else if self.source == 3 {
                            "VSTHEMES  ·  Оригинал  ·  ZIP распакуется автоматически"
                        } else {
                            "MotionBGs  ·  Видео MP4"
                        }
                        .into(),
                    );
                    ui.set_shop_more(p.next.is_some());
                    self.tiles.set_vec(
                        p.items
                            .iter()
                            .map(|item| Tile {
                                title: item.title.as_str().into(),
                                active: item.uhd,
                                ..Default::default()
                            })
                            .collect::<Vec<_>>(),
                    );
                    ui.set_goods(self.tiles.clone().into());
                    let items = Arc::new(p.items.clone());
                    let id = self.generation.load(Ordering::Relaxed);
                    for lane in 0..3 {
                        let items = items.clone();
                        let g = self.generation.clone();
                        let tx = self.tx.clone();
                        thread::spawn(move || {
                            for j in (lane..items.len()).step_by(3) {
                                if id != g.load(Ordering::Relaxed) {
                                    break;
                                }
                                if let Ok(bytes) = store::cover(&items[j])
                                    && id == g.load(Ordering::Relaxed)
                                {
                                    let _ = tx.send(Event::Picture(id, j, bytes));
                                }
                            }
                        });
                    }
                    self.page = Some(p);
                }
                Event::Picture(id, j, bytes) => {
                    if id != self.generation.load(Ordering::Relaxed) {
                        continue;
                    }
                    if let Some(mut tile) = self.tiles.row_data(j) {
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
        None
    }
}
