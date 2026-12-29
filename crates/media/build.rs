//! Decides whether this program gets our own decoders for H.264 and AAC. Who gives such a decoder to others
//! can need a licence for patents, so what we publish goes without. `.github/workflows/release.yml` sets
//! the variable.

fn main() {
    println!("cargo::rerun-if-env-changed=HEDGEWREN_WITHOUT_H264_AND_AAC");
    println!("cargo::rustc-check-cfg=cfg(h264_and_aac)");
    if std::env::var_os("HEDGEWREN_WITHOUT_H264_AND_AAC").is_none() {
        println!("cargo::rustc-cfg=h264_and_aac");
    }
}
