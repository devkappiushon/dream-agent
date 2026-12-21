#[test]
fn delete_all_also_deletes_vectors() {
    let m = dream_memory::MemoryStore::open_in_memory().unwrap();
    m.set_fact("k", "zebra quokka secretvalue", "test").unwrap();
    m.rebuild_vector_index().unwrap();
    assert!(!m.search_vector("zebra quokka", 5).unwrap().is_empty());
    m.delete_all().unwrap();
    assert!(
        m.search_vector("zebra quokka", 5).unwrap().is_empty(),
        "deleted memory still in vector index"
    );
    let exp = m.export_json().unwrap();
    assert!(exp.get("vectors").is_some(), "export omits vectors table");
}
