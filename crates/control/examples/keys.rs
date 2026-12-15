fn main() {
    let (e, _c) = rekordcraft_engine::Engine::offline();
    for k in e.controls.keys() {
        if k.group == "[Channel1]" || !k.group.starts_with("[Channel") && !k.group.starts_with("[Sampler") && !k.group.starts_with("[PreviewDeck") {
            println!("{k}");
        }
    }
}
