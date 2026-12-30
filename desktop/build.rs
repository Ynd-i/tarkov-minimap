use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=../package.json");
    println!("cargo:rerun-if-changed=../assets/icon.ico");
    println!("cargo:rerun-if-changed=resources");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let package: serde_json::Value =
        serde_json::from_str(include_str!("../package.json")).expect("invalid package.json");
    let version = package["version"].as_str().expect("missing version");
    // Windows stores four integers separately from the display version.
    let numeric = version.split(['-', '+']).next().unwrap();
    let resource = format!(
        include_str!("resources/minimap.rc.in"),
        product = package["productName"]
            .as_str()
            .expect("missing productName"),
        description = package["description"]
            .as_str()
            .expect("missing description"),
        version = version,
        fields = numeric.replace('.', ","),
    );
    let manifest = include_str!("resources/minimap.manifest.in").replace("@VERSION@", numeric);
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("minimap.manifest"), manifest).unwrap();
    let rc = out.join("minimap.rc");
    fs::write(&rc, resource).unwrap();
    embed_resource::compile_for(
        rc,
        [env!("CARGO_PKG_NAME")],
        embed_resource::ParamsIncludeDirs(["../assets"]),
    )
    .manifest_required()
    .expect("could not compile Windows resources");
}
