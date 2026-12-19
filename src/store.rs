use crate::{
    model::{Scene, data},
    package,
};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use std::{
    fs,
    io::{Read, Seek},
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
};
use tempfile::NamedTempFile;
use url::Url;

pub const WORKSHOP: &str = "https://steamcommunity.com/app/431960/workshop/";
pub const START: [&str; 4] = [
    "https://motionbgs.com/",
    "https://motionbgs.com/tag:nature/",
    "https://motionbgs.com/tag:space/",
    "https://vsthemes.org/wallpapers/",
];
const FEED: &str = "https://t.me/s/versusthemes";

#[derive(Clone, Debug)]
pub struct Item {
    pub title: String,
    pub page: Url,
    cover: Url,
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
        let Some(cover) = ["data-src", "data-original", "src"]
            .iter()
            .find_map(|k| attr(img, k).and_then(|s| link(base, s)))
        else {
            continue;
        };
        if !items.iter().any(|i: &Item| i.page == url) {
            items.push(Item {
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
pub fn catalog(url: Url) -> Result<Page> {
    let vs = url.as_str() == START[3];
    let mut page = if url.host_str() == Some("t.me") {
        feed(&html(url)?.0)?
    } else {
        match html(url) {
            Ok((h, base)) => parse(&base, &h),
            Err(_) if vs => Page {
                items: vec![],
                next: None,
                mirror: false,
            },
            Err(e) => return Err(e),
        }
    };
    if page.items.is_empty() && !page.mirror && vs {
        page = feed(&html(Url::parse(FEED)?)?.0)?;
    }
    ensure!(
        !page.items.is_empty(),
        "Источник не вернул обои. Попробуйте другую категорию"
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
    if fs::metadata(&path).is_ok_and(|m| m.len() == 320 * 180 * 4) {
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
        .resize_to_fill(320, 180, image::imageops::FilterType::Triangle)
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
    let (h, base) = html(item.page.clone())?;
    let url =
        download(&base, &h, ultra).context("Нет прямой загрузки. Откройте страницу автора")?;
    let key = ident(&url);
    let path = |ext: &str| data().join("Store").join(format!("{key}.{ext}"));
    let target = if let Some(existing) = ["mp4", "pkg", "zip"]
        .iter()
        .map(|s| path(s))
        .find(|p| p.is_file())
    {
        existing
    } else {
        let (mut f, _) = fetch(url, 1 << 30)?;
        let mut magic = [0; 12];
        f.rewind()?;
        f.read_exact(&mut magic)?;
        let ext = if &magic[4..8] == b"ftyp" {
            "mp4"
        } else if &magic[..4] == b"PK\x03\x04" {
            "zip"
        } else if &magic[4..7] == b"PKG" {
            "pkg"
        } else {
            bail!("Источник не отдал MP4, PKG или ZIP. Откройте оригинал")
        };
        let out = path(ext);
        f.persist_noclobber(&out)?;
        out
    };
    let mut scene = package::import(&target)?;
    scene.name = item.title.clone();
    scene.validate()?;
    Ok(scene)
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
        ensure!(cover(item)?.len() == 320 * 180 * 4);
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
        ensure!(cover(&p.items[0])?.len() == 320 * 180 * 4);
        ensure!(!catalog(p.next.unwrap())?.items.is_empty());
        Ok(())
    }
}
