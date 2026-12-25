fn main() {
    println!("cargo:rerun-if-changed=c");
    let mut c = cc::Build::new();
    c.opt_level(2).warnings(true).file("c/decoder.c").file("c/sound.c").file("c/text.c");
    // Where their headers are, as they say it themselves.
    let asked = std::process::Command::new("pkg-config").args(["--cflags", "libavcodec", "libpipewire-0.3", "pangocairo"]).output().expect("pkg-config");
    assert!(asked.status.success(), "libavcodec, libpipewire and pango are needed");
    for flag in String::from_utf8_lossy(&asked.stdout).split_whitespace() { match flag.strip_prefix("-I") { Some(dir) => { c.flag("-isystem").flag(dir); } None => { c.flag(flag); } } }
    c.compile("omaphone_c");
    for lib in ["avcodec", "avutil", "pipewire-0.3", "pangocairo-1.0", "pango-1.0", "cairo", "gobject-2.0", "glib-2.0"] { println!("cargo:rustc-link-lib={lib}") }
}
