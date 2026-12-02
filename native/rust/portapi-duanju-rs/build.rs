fn main() {
    // 本 crate 与依赖的 portapi-html-parser-rs 都由 rust-anything 生成，各自导出同名
    // C 入口 rust_anything_call/rust_anything_free；作为 cdylib 链接时允许多重定义
    // （本地对象优先，仅影响本地 diff/gate 构建）。
    println!("cargo:rustc-link-arg=-Wl,--allow-multiple-definition");
}
