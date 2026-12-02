fn main() {
    let out = portapi_models_rs::call_json("PortDisplayTitle", "[\"ab\"]");
    println!("{out}");
    let out2 = portapi_models_rs::call_json("PortSanitizeText", "[\"ab\"]");
    println!("{out2}");
}
