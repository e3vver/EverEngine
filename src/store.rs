use crate::{
    model::{Scene, data},
    package,
};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use std::{fs, io::Read, os::windows::process::CommandExt, path::PathBuf, process::Command};
use tempfile::NamedTempFile;
use url::Url;

pub const WORKSHOP: &str = "https://steamcommunity.com/app/431960/workshop/";
pub const START: [&str; 5] = [
    "https://motionbgs.com/",
    "https://motionbgs.com/tag:nature/",
    "https://motionbgs.com/tag:space/",
    "https://vsthemes.org/wallpapers/",
    "https://motionbgs.com/4k/",
];
const FEED: &str = "https://t.me/s/versusthemes";

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub page: Url,
    cover: Url,
    pub uhd: bool,
}
pub struct Page {
    pub items: Vec<Item>,
    pub next: Option<Url>,
    pub mirror: bool,
}

fn allowed(u: &Url) -> bool {
    let Some(host) = u.host_str() else {
        return false;
    };
    u.scheme() == "https"
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && (matches!(
            host,
            "motionbgs.com" | "www.motionbgs.com" | "t.me" | "vsthemes.org" | "www.vsthemes.org"
        ) || host.ends_with(".vsthemes.org")
            || host.ends_with(".telesco.pe")
            || host.ends_with(".cdn-telegram.org"))
}
fn fetch(mut url: Url, cap: u64) -> Result<(NamedTempFile, Url)> {
    let dir = data().join("Store");
    fs::create_dir_all(&dir)?;
    let curl =
        PathBuf::from(std::env::var_os("SystemRoot").context("Windows")?).join("System32/curl.exe");
    for _ in 0..5 {
        ensure!(allowed(&url), "Ссылка вне каталога");
        let file = NamedTempFile::new_in(&dir)?;
        let result = Command::new(&curl)
            .creation_flags(0x08000000)
            .args([
                "--disable",
                "--silent",
                "--retry",
                "1",
                "--retry-max-time",
                "22",
                "--fail",
                "--proto",
                "=https",
                "--connect-timeout",
                "7",
                "--max-time",
                if cap > 10 << 20 { "240" } else { "17" },
                "--max-filesize",
                &cap.to_string(),
                "--user-agent",
                concat!(
                    "EverEngine/",
                    env!("CARGO_PKG_VERSION"),
                    " (+https://github.com/e3vver/EverEngine)"
                ),
                "--write-out",
                "%{http_code}\n%{redirect_url}",
                "--output",
            ])
            .arg(file.path())
            .arg("--")
            .arg(url.as_str())
            .output()
            .context("Требуется curl.exe из Windows")?;
        let msg = String::from_utf8_lossy(&result.stdout);
        let (http, to) = msg.split_once('\n').unwrap_or(("000", ""));
        let http = http.trim();
        ensure!(
            result.status.success(),
            "{} недоступен (HTTP {http}, curl {})",
            url.host_str().unwrap_or_default(),
            result.status.code().unwrap_or(-1)
        );

        if http == "200" {
            ensure!(
                (1..=cap).contains(&file.as_file().metadata()?.len()),
                "Неверный размер файла"
            );
            return Ok((file, url));
        }
        ensure!(http.starts_with('3') && !to.is_empty(), "HTTP {http}");
        url = Url::parse(to)?;
    }
    bail!("Слишком много перенаправлений")
}
fn html(url: Url) -> Result<(String, Url)> {
    let (f, base) = fetch(url, 5 << 20)?;
    Ok((fs::read_to_string(f.path())?, base))
}
fn clean(s: &str) -> String {
    s.trim()
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
}
fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let s = tag.split_once(&format!(" {key}="))?.1;
    match s.chars().next()? {
        q @ ('"' | '\'') => s[1..].split_once(q).map(|p| p.0),
        _ => s.split([' ', '>', '\n', '\t']).next(),
    }
}
fn link(base: &Url, s: &str) -> Option<Url> {
    let mut u = base.join(&clean(s)).ok()?;
    if u.scheme() == "http" {
        u.set_scheme("https").ok()?;
    }
    allowed(&u).then_some(u)
}
fn parse(base: &Url, h: &str) -> Page {
    let mut items = vec![];
    let mut next = None;
    let motion = base
        .host_str()
        .is_some_and(|s| s.ends_with("motionbgs.com"));
    let anchors = Regex::new(r"(?is)<a\s([^>]{1,2048})>(.{0,8192}?)</a>").unwrap();
    let vs = Regex::new(r"/wallpapers/(?:[\w-]+/)*\d+-").unwrap();
    let page_num = Regex::new(r"/(?:page/)?(\d+)/?$").unwrap();
    let number = |u: &Url| {
        page_num
            .captures(u.path())
            .and_then(|c| c[1].parse::<usize>().ok())
            .unwrap_or(1)
    };
    for a in anchors.captures_iter(h) {
        let tag = format!(" {}", &a[1]);
        let Some(url) = attr(&tag, "href").and_then(|s| link(base, s)) else {
            continue;
        };
        if url.host_str() != base.host_str() {
            continue;
        }
        if attr(&tag, "rel") == Some("next")
            || number(&url) == number(base).saturating_add(1)
                && (motion || url.path().contains("/page/"))
        {
            next = Some(url);
            continue;
        }
        let Some(img) = a[2]
            .split_once("<img")
            .and_then(|p| p.1.split_once('>'))
            .map(|p| p.0)
        else {
            continue;
        };
        let Some(title) = attr(&tag, "title").or_else(|| attr(img, "alt")) else {
            continue;
        };
        if if motion {
            !title.to_lowercase().contains("live wallpaper")
        } else {
            !vs.is_match(url.path())
        } {
            continue;
        }
        let high = a[2]
            .split_once("<source")
            .and_then(|p| p.1.split_once('>'))
            .and_then(|(tag, _)| attr(tag, "srcset"))
            .and_then(|s| link(base, s));
        let Some(cover) = high.or_else(|| {
            ["data-src", "data-original", "src"]
                .iter()
                .find_map(|k| attr(img, k).and_then(|s| link(base, s)))
        }) else {
            continue;
        };
        if !items.iter().any(|i: &Item| i.page == url) {
            items.push(Item {
                uhd: a[2].contains(" 4K ") || cover.path().contains("3840x2160"),
                page: url,
                cover,
                title: clean(title.trim_end_matches(" live wallpaper"))
                    .chars()
                    .take(120)
                    .collect(),
            });
        }
        if items.len() >= 80 {
            break;
        }
    }
    Page {
        items,
        next,
        mirror: false,
    }
}
fn feed(h: &str) -> Result<Page> {
    let photo = Regex::new(r"background-image:url\('(https://[^']+)'\)").unwrap();
    let id = Regex::new(r"vsthemes\.org/s/([0-9]+)").unwrap();
    let mut items = vec![];
    let mut next = None;
    for post in h.split("data-post=\"versusthemes/").skip(1) {
        if let Some(n) = post.split('"').next().and_then(|s| s.parse::<u64>().ok())
            && next.is_none()
        {
            next = Some(Url::parse(&format!("{FEED}?before={n}"))?);
        }
        let Some(title) = post
            .split_once("Живые обои «")
            .and_then(|p| p.1.split_once('»'))
        else {
            continue;
        };
        let Some(image) = photo.captures(post) else {
            continue;
        };
        let Some(key) = id.captures(post) else {
            continue;
        };
        let cover = Url::parse(&image[1])?;
        if allowed(&cover) {
            items.push(Item {
                uhd: false,
                page: Url::parse(&format!("https://vsthemes.org/s/{}", &key[1]))?,
                cover,
                title: clean(title.0).chars().take(120).collect(),
            });
        }
    }
    items.reverse();
    Ok(Page {
        items,
        next,
        mirror: true,
    })
}
pub const VS_FILTERS: [&str; 18] = [
    "",
    "anime/",
    "games/",
    "girl/",
    "cars/",
    "abstract/",
    "nature/",
    "space/",
    "music/",
    "fantasy/",
    "cities/",
    "animals/",
    "minimal/",
    "computer/",
    "cartoons/",
    "films/",
    "other/",
    "memes/",
];
pub fn listing(source: usize, category: usize, query: &str) -> Result<Url> {
    let vs = source == 3;
    let base = Url::parse(START[source])?;
    if query.trim().is_empty() {
        if vs {
            return Ok(base.join(VS_FILTERS.get(category).context("Категория не найдена")?)?);
        }
        return Ok(base);
    }
    let mut url = base.join("/search")?;
    url.query_pairs_mut().append_pair("q", query.trim());
    if vs {
        url.query_pairs_mut()
            .append_pair("cat", "30")
            .append_pair("special", "0");
    }
    Ok(url)
}
fn site_catalog(base: &Url) -> Result<Page> {
    let data = crate::versus::visit(base, None)?;
    let v: serde_json::Value = serde_json::from_str(&data)?;
    let rows = v["items"]
        .as_array()
        .context("VSTHEMES не вернул каталог")?;
    let mut items = Vec::new();
    for row in rows {
        let Some(page) = row[0].as_str().and_then(|s| link(base, s)) else {
            continue;
        };
        if page.host_str() != Some("vsthemes.org")
            || !page.path().starts_with("/wallpapers/")
            || !page.path().ends_with(".html")
            || items.iter().any(|i: &Item| i.page == page)
        {
            continue;
        }
        let Some(cover) = row[2].as_str().and_then(|s| link(base, s)) else {
            continue;
        };
        let raw = row[1].as_str().unwrap_or("").trim();
        let title = raw
            .strip_prefix("Живые обои «")
            .and_then(|s| s.strip_suffix('»'))
            .unwrap_or(raw)
            .chars()
            .take(120)
            .collect();
        items.push(Item {
            uhd: false,
            page,
            cover,
            title,
        });
    }
    let next = v["next"]
        .as_str()
        .filter(|s| !s.is_empty())
        .and_then(|s| link(base, s))
        .filter(|u| {
            u.host_str() == base.host_str()
                && u != base
                && (u.path().starts_with("/wallpapers/") || u.path() == "/search")
        });
    if items.is_empty() {
        ensure!(
            base.path() == "/search" && v["title"].as_str().is_some_and(|s| s.contains("Поиск")),
            "VSTHEMES не отдал ленту. Проверьте подключение и WebView2"
        );
    }
    Ok(Page {
        items,
        next,
        mirror: false,
    })
}
pub fn catalog(url: Url) -> Result<Page> {
    let page = match url.host_str() {
        Some("t.me") => feed(&html(url)?.0)?,
        Some("vsthemes.org") => match site_catalog(&url) {
            Ok(p) => p,
            Err(_) if url.as_str() == START[3] => feed(&html(Url::parse(FEED)?)?.0)?,
            Err(e) => return Err(e),
        },
        _ => {
            let (h, base) = html(url)?;
            parse(&base, &h)
        }
    };
    ensure!(
        !page.items.is_empty(),
        "Обои не найдены. Измените запрос или выберите другую категорию"
    );
    Ok(page)
}
fn ident(url: &Url) -> String {
    use std::hash::{Hash, Hasher};
    let mut hash = std::hash::DefaultHasher::new();
    url.as_str().hash(&mut hash);
    format!("{:016x}", hash.finish())
}
pub fn cover(item: &Item) -> Result<Vec<u8>> {
    let path = data()
        .join("Store")
        .join(format!("{}.thumb", ident(&item.cover)));
    if fs::metadata(&path).is_ok_and(|m| m.len() == 480 * 270 * 4) {
        return Ok(fs::read(path)?);
    }
    let (f, _) = fetch(item.cover.clone(), 6 << 20)?;
    let mut reader = image::ImageReader::open(f.path())?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(48 << 20);
    reader.limits(limits);
    let bytes = reader
        .decode()?
        .resize_to_fill(480, 270, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
        .into_raw();
    let _ = package::atomic_write(&path, &bytes);
    Ok(bytes)
}
fn download(base: &Url, h: &str, ultra: bool) -> Option<Url> {
    let tags = Regex::new(r"(?is)<a\s[^>]{1,2048}>").unwrap();
    let mut links = tags
        .find_iter(h)
        .filter_map(|m| link(base, attr(m.as_str(), "href")?));
    if base.host_str()?.ends_with("motionbgs.com") {
        let mut choices = links
            .filter(|u| {
                u.host_str() == base.host_str()
                    && (u.path().starts_with("/dl/hd/") || u.path().starts_with("/dl/4k/"))
            })
            .collect::<Vec<_>>();
        choices.sort_by_key(|u| ultra != u.path().starts_with("/dl/4k/"));
        choices.into_iter().next()
    } else {
        links.find(|u| {
            let p = u.path().to_ascii_lowercase();
            u.host_str()
                .is_some_and(|s| s == "vsthemes.org" || s.ends_with(".vsthemes.org"))
                && (p.ends_with(".mp4")
                    || p.ends_with(".zip")
                    || p.ends_with(".pkg")
                    || p.contains("/download/")
                    || p.ends_with("/download.php"))
        })
    }
}
pub fn install(item: &Item, ultra: bool) -> Result<Scene> {
    let vs = item.page.host_str() == Some("vsthemes.org");
    let url = if vs {
        item.page.clone()
    } else {
        let (h, base) = html(item.page.clone())?;
        download(&base, &h, ultra).context("Нет прямой загрузки. Откройте страницу автора")?
    };
    let key = ident(&url);
    let dir = data().join("Store");
    fs::create_dir_all(&dir)?;
    let path = |ext: &str| dir.join(format!("{key}.{ext}"));
    let cached = ["mp4", "pkg", "zip", "webm"]
        .iter()
        .map(|s| path(s))
        .find(|p| p.is_file());
    let fresh = cached.is_none();
    let target = if let Some(existing) = cached {
        existing
    } else {
        let temp = tempfile::tempdir_in(&dir)?;
        let part = temp.path().join("wallpaper.download");
        if vs {
            if let Err(e) = crate::versus::visit(&url, Some(&part)) {
                if part.exists() || !e.to_string().contains("не начал загрузку") {
                    return Err(e);
                }
                crate::versus::visit(&url, Some(&part))?;
            }
        } else {
            let (f, _) = fetch(url, 1 << 30)?;
            f.persist(&part)?;
        }
        let mut f = fs::File::open(&part)?;
        ensure!(
            (12..=1 << 30).contains(&f.metadata()?.len()),
            "Неверный размер обоев"
        );
        let mut magic = [0; 12];
        f.read_exact(&mut magic)?;
        drop(f);
        let ext = if &magic[4..8] == b"ftyp" {
            "mp4"
        } else if &magic[..4] == b"PK\x03\x04" {
            "zip"
        } else if &magic[4..7] == b"PKG" {
            "pkg"
        } else if magic.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
            "webm"
        } else {
            bail!("Источник не отдал видео, PKG или ZIP. Откройте оригинал")
        };
        let out = path(ext);
        fs::rename(&part, &out)?;
        out
    };
    let scene = package::import(&target).and_then(|mut s| {
        s.name = item.title.clone();
        s.validate()?;
        Ok(s)
    });
    if fresh && scene.is_err() {
        let _ = fs::remove_file(&target);
    }
    scene
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_sources() -> Result<()> {
        let base = Url::parse(START[0])?;
        let p = parse(
            &base,
            r#"<a title="Stars &amp; Sky live wallpaper" href=/stars><picture><img src=/cover.jpg></picture></a><a href=/2/>2</a>"#,
        );
        assert_eq!(p.items[0].title, "Stars & Sky");
        assert_eq!(p.next.unwrap().path(), "/2/");
        let links = "<a href=/dl/4k/123></a><a href=/dl/hd/123></a>";
        assert_eq!(download(&base, links, false).unwrap().path(), "/dl/hd/123");
        assert_eq!(download(&base, links, true).unwrap().path(), "/dl/4k/123");
        for bad in [
            "file:///C:/test",
            "https://vsthemes.org.example.org/",
            "https://motionbgs.com@localhost/",
            "https://motionbgs.com:8080/a",
        ] {
            assert!(!allowed(&Url::parse(bad)?))
        }
        let base = Url::parse(START[3])?;
        let p = parse(
            &base,
            r#"<a href="/wallpapers/space/20234-test.html"><img data-src="/a.jpg" alt="Test"></a><a href="/wallpapers/page/2/">2</a>"#,
        );
        assert_eq!(p.items.len(), 1);
        assert_eq!(p.next.unwrap().path(), "/wallpapers/page/2/");
        assert!(
            download(
                &base,
                "<a href=/launcher.exe><a href=https://example.com/a.mp4>",
                false
            )
            .is_none()
        );
        assert_eq!(
            download(&base, "<a href='/file.zip'>", false)
                .unwrap()
                .path(),
            "/file.zip"
        );
        Ok(())
    }
    #[test]
    #[ignore = "opt-in HTTPS"]
    fn real_catalog() -> Result<()> {
        if std::env::var_os("EVERENGINE_STORE_TEST").is_none() {
            return Ok(());
        }
        let p = catalog(Url::parse(START[2])?)?;
        ensure!(!catalog(p.next.unwrap())?.items.is_empty());
        let item = &p.items[0];
        ensure!(cover(item)?.len() == 480 * 270 * 4);
        let s = install(item, false)?;
        ensure!(s.layers[0].has_video);
        if let crate::model::Source::File(path) = &s.layers[0].source {
            println!(
                "MP4: {} {} bytes",
                path.display(),
                fs::metadata(path)?.len()
            );
        }
        let p = catalog(Url::parse(START[3])?)?;
        println!("VSTHEMES {} cards via feed={}", p.items.len(), p.mirror);
        ensure!(cover(&p.items[0])?.len() == 480 * 270 * 4);
        ensure!(!catalog(p.next.unwrap())?.items.is_empty());
        if std::env::var_os("EVERENGINE_VS_TEST").is_some() {
            ensure!(!p.mirror);
            let search = catalog(listing(3, 0, "space")?)?;
            let next = catalog(search.next.context("Нет второй страницы")?)?;
            println!("Search {} + {} cards", search.items.len(), next.items.len());
            ensure!(search.items[0].page != next.items[0].page);
            let motion = catalog(listing(0, 0, "space")?)?;
            println!("MotionBGs search: {}", motion.items.len());
            for slug in [
                "animals/76390-irbis-cat-bird",
                "nature/76231-melancholy-hour",
            ] {
                let mut item = p.items[0].clone();
                item.page = Url::parse(START[3])?.join(&format!("{slug}.html"))?;
                let scene = install(&item, true)?;
                println!(
                    "Installed {}: {} layers, video={}, pkg={}",
                    slug,
                    scene.layers.len(),
                    scene.layers[0].has_video,
                    scene.imported
                );
                ensure!(scene.imported || scene.layers[0].has_video);
            }
        }
        Ok(())
    }
}
