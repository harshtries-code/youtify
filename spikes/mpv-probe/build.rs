#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
fn main() {
    println!(r"cargo:rustc-link-search=vendor/mpv-dev-x86_64");
}

#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
fn main() {
    println!(r"cargo:rustc-link-search=vendor/mpv-dev-aarch64");
}

#[cfg(not(all(windows, any(target_arch = "x86_64", target_arch = "aarch64"))))]
compile_error!("The mpv probe needs Windows x64 or ARM64.");
