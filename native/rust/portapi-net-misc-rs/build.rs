fn main() {
    // 本 crate 与其他 rust-anything 生成的 cdylib 各自导出同名 C 入口
    // rust_anything_call/rust_anything_free；作为 cdylib 链接时允许多重定义
    // （本地对象优先，仅影响本地 diff/gate 构建）。第 27/42/61/66 单元先例。
    println!("cargo:rustc-link-arg=-Wl,--allow-multiple-definition");
}
