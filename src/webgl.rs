use anyhow::{Context, Result, bail, ensure};
use naga::{
    ShaderStage,
    back::hlsl,
    front::glsl,
    valid::{Capabilities, ValidationFlags, Validator},
};
use regex::Regex;
use std::ffi::CString;
use windows::{Win32::Graphics::Direct3D::Fxc::*, core::PCSTR};

pub const EXAMPLE: &str = r#"precision highp float;
uniform vec2 u_resolution;
uniform float u_time;

void main() {
    vec2 p = (gl_FragCoord.xy - 0.5 * u_resolution) / u_resolution.y;
    float t = u_time * 0.45;
    float wave = sin(8.0 * p.x + t) * 0.12 + sin(5.0 * p.y - t) * 0.18;
    float d = abs(p.y + wave);
    vec3 glow = 0.5 + 0.5 * cos(vec3(0.0, 1.7, 3.8) + p.x * 4.0 + t);
    gl_FragColor = vec4(glow * exp(-6.0 * d) + 0.04, 1.0);
}"#;

const PREAMBLE: &str = r#"#version 450
layout(std140,binding=0) uniform EverParams {
  vec4 geometry;
  vec4 layer;
  vec4 clockData;
  vec4 tint;
  vec4 effects;
  vec4 renderSize;
  vec4 interaction;
} everParams;
layout(location=0) in vec2 everUv;
layout(location=0) out vec4 everOutput;
vec4 everColor;
vec2 everResolution;
vec2 everCoord;
vec2 everMouse;
float everTime;
"#;
const SAMPLE: &str = r#"
layout(binding=1) uniform texture2D everSource;
layout(binding=2) uniform texture2D everChroma;
vec4 everSample(vec2 p) {
    ivec2 dim = textureSize(everSource, 0);
    ivec2 pos=clamp(ivec2(p * vec2(dim)),ivec2(0),dim-1);
    vec4 c=texelFetch(everSource,pos,0);
    float m=everParams.interaction.w;
    if(m==0.0 || everParams.layer.z!=1.0)return c;
    vec2 uv=texelFetch(everChroma,pos/2,0).rg - vec2(128.0/255.0);
    float y=c.r;
    if(m<=2.0){y=(y-16.0/255.0)*255.0/219.0;uv*=255.0/224.0;}
    vec3 rgb=mod(m,2.0)==1.0 ? vec3(1.5748*uv.y,-0.187324*uv.x-0.468124*uv.y,1.8556*uv.x):vec3(1.402*uv.y,-0.344136*uv.x-0.714136*uv.y,1.772*uv.x);
    return vec4(clamp(vec3(y)+rgb,0.0,1.0),1.0);
}
"#;
fn prepare(input: &str) -> Result<String> {
    ensure!(
        !input.is_empty() && input.len() <= 32768,
        "Вставьте фрагментный GLSL до 32 КиБ"
    );
    let clean = Regex::new(r"(?s)/\*.*?\*/|//[^\n]*")?.replace_all(input, "");
    let mut body = String::new();
    for line in clean.lines() {
        let x = line.trim_start();
        if x.starts_with("#version") || x.starts_with("#extension") {
            continue;
        }
        ensure!(
            !x.starts_with('#') || x.starts_with("#define "),
            "Не поддерживается директива {x}"
        );
        body.push_str(line);
        body.push('\n');
    }
    ensure!(
        !Regex::new(r"\b(while|do|buffer|shared|imageStore|atomicAdd|discardInvocation)\b")?
            .is_match(&body),
        "Используйте ограниченный цикл for"
    );
    let loops = Regex::new(r"\bfor\s*\(([^;]*);([^;]*);([^)]*)\)")?;
    let limit = Regex::new(r"[<>]=?\s*(\d+)\s*$")?;
    for l in loops.captures_iter(&body) {
        let Some(n) = limit.captures(&l[2]) else {
            bail!("Укажите постоянную границу цикла for")
        };
        ensure!(n[1].parse::<u32>()? <= 512, "Предел цикла превышает 512");
    }
    let mut declarations = String::new();
    let mut setup = String::new();
    let mut has_sample = false;
    let uniforms = Regex::new(r"\buniform\s+(?:(?:lowp|mediump|highp)\s+)?(\w+)\s+(\w+)\s*;")?;
    for cap in uniforms.captures_iter(&body) {
        let ty = &cap[1];
        let name = &cap[2];
        if ty == "sampler2D" {
            has_sample = true;
            continue;
        }
        let val = match (ty, name) {
            ("float", "u_time" | "uTime" | "time" | "iTime" | "iGlobalTime") => "everTime",
            ("vec2", "u_resolution" | "uResolution" | "resolution" | "iResolution") => {
                "everResolution"
            }
            ("vec3", "iResolution" | "resolution" | "u_resolution" | "uResolution") => {
                "vec3(everResolution,1.0)"
            }
            ("vec2", "mouse" | "u_mouse" | "uMouse") => "everMouse",
            ("vec4", "iMouse") => "vec4(everMouse,0.0,0.0)",
            ("float", "iTimeDelta") => "(1.0/60.0)",
            ("int", "iFrame") => "int(everTime*60.0)",
            _ => bail!("Добавьте значение вместо uniform {ty} {name}"),
        };
        declarations.push_str(&format!("{ty} {name};\n"));
        setup.push_str(&format!("{name} = {val};\n"));
    }
    body = uniforms.replace_all(&body, "").into_owned();
    for (name, ty, val) in [
        ("iResolution", "vec3", "vec3(everResolution,1.0)"),
        ("iTime", "float", "everTime"),
        ("iMouse", "vec4", "vec4(everMouse,0.0,0.0)"),
        ("iFrame", "int", "int(everTime*60.0)"),
        ("iTimeDelta", "float", "1.0/60.0"),
    ] {
        if Regex::new(&format!(r"\b{name}\b"))?.is_match(&body)
            && !declarations.contains(&format!(" {name};"))
        {
            declarations.push_str(&format!("{ty} {name};\n"));
            setup.push_str(&format!("{name}={val};\n"));
        }
    }
    let varying = Regex::new(r"\b(?:varying|in)\s+(?:(?:lowp|mediump|highp)\s+)?vec2\s+(\w+)\s*;")?;
    for c in varying.captures_iter(&body) {
        declarations.push_str(&format!("vec2 {};\n", &c[1]));
        setup.push_str(&format!("{}=vec2(everUv.x,1.0-everUv.y);\n", &c[1]));
    }
    body = varying.replace_all(&body, "").into_owned();
    let out = Regex::new(
        r"(?:layout\s*\(\s*location\s*=\s*0\s*\)\s*)?\bout\s+(?:(?:lowp|mediump|highp)\s+)?vec4\s+(\w+)\s*;",
    )?;
    let result = out
        .captures(&body)
        .map(|c| c[1].to_owned())
        .unwrap_or("everColor".into());
    body = out.replace_all(&body, "vec4 $1;").into_owned();
    body = Regex::new(r"\bprecision\s+\w+\s+\w+\s*;")?
        .replace_all(&body, "")
        .into_owned();
    body = Regex::new(r"\bgl_FragCoord\b")?
        .replace_all(&body, "vec4(everCoord,0.0,1.0)")
        .into_owned();
    body = Regex::new(r"\bgl_FragColor\b")?
        .replace_all(&body, "everColor")
        .into_owned();
    let tex = Regex::new(r"\b(?:texture2D|texture)\s*\(\s*\w+\s*,")?;
    has_sample |= tex.is_match(&body);
    body = tex.replace_all(&body, "everSample(").into_owned();
    let main = Regex::new(r"\bvoid\s+main\s*\(")?;
    let call = if main.is_match(&body) {
        body = main.replace(&body, "void everUser(").into_owned();
        format!("everUser();everOutput={result};")
    } else {
        ensure!(
            body.contains("mainImage"),
            "Нужна функция void main() или void mainImage(out vec4, in vec2)"
        );
        "mainImage(everColor,everCoord);everOutput=everColor;".into()
    };
    let sample = if has_sample { SAMPLE } else { "" };
    Ok(format!(
        "{PREAMBLE}{sample}{declarations}\n{body}\nvoid main() {{
        everResolution=everParams.renderSize.ww*vec2(everParams.effects.w,1.0);
        everCoord=vec2(everUv.x,1.0-everUv.y)*everResolution;
        everMouse=vec2(0.5+everParams.interaction.y,0.5-everParams.interaction.z)*everResolution;
        everTime=everParams.clockData.x*everParams.clockData.z;
        {setup}
        {call}
        everOutput*=vec4(everParams.tint.xyz,everParams.layer.y);
    }}"
    ))
}
pub fn compile(input: &str) -> Result<Vec<u8>> {
    let gl = prepare(input)?;
    let module = glsl::Frontend::default()
        .parse(&ShaderStage::Fragment.into(), &gl)
        .map_err(|e| anyhow::anyhow!("{}", e.emit_to_string(&gl)))?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|e| anyhow::anyhow!("{}", e.emit_to_string(&gl)))?;
    let opts = hlsl::Options {
        shader_model: hlsl::ShaderModel::V5_0,
        ..Default::default()
    };
    let mut code = String::new();
    let meta = hlsl::Writer::new(&mut code, &opts, &hlsl::PipelineOptions::default())
        .write(&module, &info, None)?;
    let entry = CString::new(
        meta.entry_point_names[0]
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e:?}"))?
            .as_str(),
    )?;
    unsafe {
        let mut blob = None;
        let mut err = None;
        let result = D3DCompile(
            code.as_ptr().cast(),
            code.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry.as_ptr().cast()),
            windows::core::s!("ps_5_0"),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut blob,
            Some(&mut err),
        );
        if result.is_err()
            && let Some(e) = err
        {
            let bytes =
                std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize());
            bail!("{}", String::from_utf8_lossy(bytes).trim_end_matches('\0'))
        }
        result.context("Невозможно скомпилировать шейдер")?;
        let b = blob.unwrap();
        Ok(
            std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize())
                .to_vec(),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn webgl_sources() -> Result<()> {
        for code in [
            EXAMPLE,
            "#version 300 es\nprecision mediump float;in vec2 uv;out vec4 fragColor;void main(){fragColor=vec4(uv,0.4,1.);}",
            "void mainImage(out vec4 fragColor, in vec2 fragCoord) {vec2 p=fragCoord / iResolution.xy; fragColor=vec4(p, sin(iTime), 1.0);}",
            "uniform sampler2D u_tex; varying vec2 uv; void main(){gl_FragColor=texture2D(u_tex,uv);}",
        ] {
            let b = compile(code)?;
            assert_eq!(&b[..4], b"DXBC");
        }
        for bad in [
            "void main(){while(true){}}",
            "not a shader",
            "void main(){bad(;}",
        ] {
            assert!(compile(bad).is_err());
        }
        Ok(())
    }
}
