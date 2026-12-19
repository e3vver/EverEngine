use crate::{model::*, package, render::Renderer};
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{Media::MediaFoundation::*, System::Com::*};
#[test]
#[ignore = "uses a Direct3D device and local media"]
fn render_local() -> anyhow::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let mut list = vec![];
    if let Some(dir) = std::env::var_os("EVERENGINE_TEST_MEDIA") {
        package::gather(&PathBuf::from(dir), &mut list, 0);
    }
    if let Some(paths) = std::env::var_os("EVERENGINE_TEST_PACKAGES") {
        list.extend(std::env::split_paths(&paths));
    }
    let mut scenes = Library::default().scenes;
    for file in list {
        println!("reading {}", file.display());
        let scene = package::import(&file)?;
        if scene.imported && scene.layers.iter().any(|l| l.motion.emitter.is_some()) {
            let mut old = scene.clone();
            for l in &mut old.layers {
                if let Some(e) = &mut l.motion.emitter {
                    e.material = Default::default();
                    l.size = l.size.min(128.);
                }
                l.motion.passes.clear();
            }
            old.layers[0].zoom = 123.;
            let mut library = Library {
                scenes: vec![old.clone()],
                active: Some(old),
                ..Default::default()
            };
            package::upgrade_effects(&mut library);
            assert_eq!(library.scenes[0].layers[0].zoom, 123.);
            assert_eq!(library.active.as_ref(), Some(&library.scenes[0]));
            for (prev, next) in library.scenes[0].layers.iter().zip(&scene.layers) {
                assert_eq!(prev.motion, next.motion);
                assert_eq!(prev.size, next.size);
            }
        }
        scenes.push(scene);
    }
    let mut r = Renderer::new(None, 800, 450, &scenes[0])?;
    for (i, s) in scenes.iter().enumerate() {
        let start = Instant::now();
        println!("loading {} ({} layers)", s.name, s.layers.len());
        r.update(s)?;
        let mut count = 0;
        let mut first = 0;
        let mut last = 0;
        let before = r.movie_frames;
        while start.elapsed().as_secs() < 15 {
            if r.draw(2.0 + count as f32 * 0.1, 0)? {
                let b = r.pixels()?;
                last = b
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (p[0] as u64 + p[2] as u64) * (i % 37) as u64)
                    .sum::<u64>();
                if count == 0 {
                    first = last;
                    if i < 5 || std::env::var_os("EVERENGINE_TEST_PACKAGES").is_some() {
                        image::save_buffer(
                            format!("target/preset{i}.png"),
                            &b,
                            r.w,
                            r.h,
                            image::ColorType::Rgba8,
                        )?;
                    }
                }
                count += 1;
            }
            if count >= 10 || r.idle() {
                break;
            }
            thread::sleep(Duration::from_millis(32));
        }
        println!(
            "{} frames, {} movie, converted={}, checksums {} {} in {:?}",
            count,
            r.movie_frames - before,
            r.converted,
            first,
            last,
            start.elapsed()
        );
        assert!(first > 10000000);
        if !r.idle() {
            assert_ne!(first, last);
        }
        if matches!(i, 0 | 2) {
            r.draw(0.5, 0)?;
            let previous = r.pixels()?;
            r.hover([0.45, 0.28]);
            r.draw(0.5, 0)?;
            let next = r.pixels()?;
            assert!(
                previous
                    .iter()
                    .zip(next)
                    .filter(|(a, b)| a.abs_diff(*b) > 3)
                    .count()
                    > 1000
            );
            println!("{} reacts to hover with time frozen", s.name);
        }
        let mut isolated = s.clone();
        isolated.layers.retain(|l| {
            l.motion
                .passes
                .iter()
                .any(|e| matches!(e.kind, 1 | 2 | 3 | 5))
        });
        for l in &isolated.layers {
            let layer = Scene {
                layers: vec![l.clone()],
                ..isolated.clone()
            };
            r.update(&layer)?;
            r.draw(0.25, 0)?;
            let a = r.pixels()?;
            r.draw(1.75, 0)?;
            let b = r.pixels()?;
            let n = a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .filter(|(x, y)| x != y)
                .count();
            println!(
                "Isolated {}: {} effects, {} masks, {n} pixels changed",
                l.name,
                l.motion.passes.len(),
                l.motion.passes.iter().filter(|e| e.mask.is_some()).count()
            );
        }
    }
    drop(r);
    unsafe {
        MFShutdown()?;
        CoUninitialize();
    }
    Ok(())
}
#[test]
#[ignore = "temporarily displays a wallpaper behind Windows desktop icons"]
fn desktop_smoke() -> anyhow::Result<()> {
    use crate::desktop::*;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    let host = Desktop::create()?;
    println!("Desktop {:?} {} {}", host.window, host.width, host.height);
    let mut r = Renderer::new(
        Some(host.window),
        host.width,
        host.height,
        &Scene::preset(1),
    )?;
    host.reveal()?;
    let start = Instant::now();
    for _ in 0..600 {
        pump();
        assert!(host.valid());
        r.draw(start.elapsed().as_secs_f32(), 0)?;
        thread::sleep(Duration::from_millis(32));
    }
    drop(r);
    drop(host);
    unsafe {
        MFShutdown()?;
        CoUninitialize();
    }
    Ok(())
}

#[test]
#[ignore = "offscreen D3D11 test"]
fn glsl_pixels() -> anyhow::Result<()> {
    let mut scene = Scene::preset(3);
    scene.layers[0].glsl=Some("void mainImage(out vec4 fragColor, in vec2 fragCoord) {fragColor = vec4(fragCoord / iResolution.xy, iTime * 0.1, 1.0);}".into());
    scene.layers[0].glsl_enabled = true;
    let mut r = Renderer::new(None, 64, 36, &scene)?;
    r.draw(2., 0)?;
    let pixels = r.pixels()?;
    println!(
        "Corners {:?} {:?}",
        &pixels[..4],
        &pixels[pixels.len() - 4..]
    );
    assert!(pixels[0] < 10 && pixels[1] > 245 && (48..=54).contains(&pixels[2]));
    assert!(pixels[pixels.len() - 4] > 245 && pixels[pixels.len() - 3] < 10);
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("red.png");
    image::save_buffer(&p, &[254, 21, 4, 255], 1, 1, image::ColorType::Rgba8)?;
    scene.layers[0].source = Source::File(p);
    scene.layers[0].glsl=Some("uniform sampler2D u_texture; varying vec2 uv;void main(){gl_FragColor=texture2D(u_texture,uv).bgra;}".into());
    r.update(&scene)?;
    r.draw(0., 0)?;
    assert_eq!(&r.pixels()?[..4], &[4, 21, 254, 255]);
    Ok(())
}

#[test]
#[ignore = "offscreen MP4 thumbnail and cache verification"]
fn video_posters() -> anyhow::Result<()> {
    use crate::posters::{self, Queue};
    let root = PathBuf::from(
        std::env::var_os("EVERENGINE_TEST_MEDIA").expect("set EVERENGINE_TEST_MEDIA"),
    );
    let mut list = vec![];
    package::gather(&root, &mut list, 0);
    let movie = list
        .iter()
        .find_map(|p| {
            package::import(p)
                .ok()
                .filter(|s| matches!(&s.layers[0].source,Source::File(v) if package::ext(v)=="mp4"))
        })
        .expect("an MP4 in the test directory");
    let mut alt = movie.clone();
    alt.name.push_str(" copy");
    let queue = Queue::new();
    for doc in [&movie, &alt] {
        queue.request(doc);
    }
    for doc in [&movie, &alt] {
        let (scene, img) = queue.ready.recv_timeout(Duration::from_secs(15))?;
        assert_eq!(&scene, doc);
        assert!(posters::path(doc).is_file());
        assert_eq!(img.dimensions(), (288, 162));
        let min = img.pixels().map(|p| p[0]).min().unwrap();
        let max = img.pixels().map(|p| p[0]).max().unwrap();
        assert!(max - min > 5);
        let fresh = Queue::new();
        fresh.request(doc);
        let (_, disk) = fresh.ready.recv_timeout(Duration::from_secs(3))?;
        assert_eq!(disk, img);
        println!(
            "{}: 288x162, R {}..{}, cached pixels match",
            scene.name, min, max
        );
    }
    Ok(())
}

#[test]
#[ignore = "offscreen D3D11 test"]
fn masked_motion() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let stripes = dir.path().join("stripes.png");
    let mask = dir.path().join("mask.png");
    image::RgbaImage::from_fn(160, 90, |x, _| {
        image::Rgba([((x % 8) * 32) as u8, 64, 16, 255])
    })
    .save(&stripes)?;
    image::RgbaImage::from_fn(160, 90, |x, _| {
        image::Rgba([if x < 80 { 0 } else { 255 }, 0, 0, 255])
    })
    .save(&mask)?;
    let mut scene = package::media(&stripes)?;
    scene.layers.push(package::media(&mask)?.layers.remove(0));
    let input = dir.path().join("input.pkg");
    package::export(&scene, &input, None)?;
    let mut doc = package::import(&input)?;
    doc.layers.pop();
    doc.layers[0].motion.effects(&serde_json::json!({"effects":[
        {"file":"effects/waterwaves/effect.json","visible":false},
        {"file":"effects/waterwaves/effect.json","passes":[{"textures":[null,"ever_1"],"constantshadervalues":{"strength":0.16,"speed":{"value":2.5}}}]}
    ]}),|k|k=="materials/ever_1.tex");
    assert_eq!(doc.layers[0].motion.passes.len(), 1);
    let output = dir.path().join("output.pkg");
    package::export(&doc, &output, None)?;
    std::fs::remove_file(input)?;
    let scene = package::import(&output)?;
    let mut r = Renderer::new(None, 160, 90, &scene)?;
    r.draw(0., 2)?;
    let first = r.pixels()?;
    r.draw(0.7, 2)?;
    let last = r.pixels()?;
    let mut changed = [0; 2];
    for (i, (a, b)) in first
        .as_chunks::<4>()
        .0
        .iter()
        .zip(last.as_chunks::<4>().0)
        .enumerate()
    {
        if a != b {
            changed[usize::from(i % 160 >= 80)] += 1;
        }
    }
    println!("Changed pixels by mask half: {changed:?}");
    assert_eq!(changed[0], 0);
    assert!(changed[1] > 5000);
    Ok(())
}

#[test]
fn import_timeline() {
    use serde_json::json;
    let mut l = Layer::default();
    l.motion.tracks(&json!({
        "origin":{"animation":{"c0":[{"frame":0,"value":0},{"frame":60,"value":100}],"options":{"length":60,"fps":30}}},
        "alpha":{"animation":{"c0":[{"frame":0,"value":0,"front":{"enabled":true,"x":20,"y":0}},{"frame":60,"value":1,"back":{"enabled":true,"x":-20,"y":0}}],"options":{"mode":"single","length":60,"fps":30}}},
        "scale":{"animation":{"c1":[{"frame":0,"value":0.25},{"frame":1,"value":1}],"options":{"startpaused":true}}}
    }),1000.,500.);
    let mut p = l.key(0.);
    let scales = l.motion.apply(0.5, &mut p);
    assert_eq!(p.x, 2.5);
    assert!((p.alpha - 15.625).abs() < 0.01);
    assert_eq!(scales, [1., 1.25]);
    let mut p = l.key(0.);
    l.motion.apply(2., &mut p);
    assert_eq!((p.x, p.alpha), (0., 100.));
}

#[test]
fn pkg_parameters() {
    let mut motion = crate::motion::Motion::default();
    motion.effects(&serde_json::json!({"effects":[{"file":"effects/lightshafts/effect.json","passes":[{"constantshadervalues":{"colorend":"0.3 0.9 1","point0":"1.43 -0.02"}},{"constantshadervalues":{"rayspeed":{"value":0.39},"rayfeather":"0.22 0.1"}}]},{"file":"effects/workshop/123/tint/effect.json","passes":[{"constantshadervalues":{"alpha":0.55}}]}]}),|_|true);
    assert_eq!(motion.passes.len(), 2);
    let p = &motion.passes[0];
    assert_eq!(p.args[1], 0.39);
    assert_eq!(p.extra[0], 1.43);
    assert_eq!(p.extra[12], 0.3);
    assert_eq!(p.extra[16], 0.22);
    assert_eq!(motion.passes[1].args[2], 0.55);
    let mut layer = Layer::particles(0);
    crate::motion::emitter(
        &mut layer,
        &serde_json::json!({"instanceoverride":{"size":1.18}}),
        &serde_json::json!({"maxcount":16,"emitter":[{"rate":0.3}],"initializer":[{"name":"lifetimerandom","min":8,"max":20},{"name":"sizerandom","min":350,"max":750},{"name":"rotationrandom","min":-0.4,"max":-0.3}],"operator":[{"name":"oscillateposition","mask":"1 0.5 0","frequencymin":0.8,"frequencymax":1.0}]}),
        [3840., 2160.],
        [11.27; 2],
    );
    assert!(layer.size > 2400.);
    assert_eq!(layer.amount, 4.);
    let e = layer.motion.emitter.unwrap();
    assert_eq!(e.material.rotation, [-0.4, -0.3]);
    assert_eq!(e.material.frequency, [0.8, 1.]);
}
