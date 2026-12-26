use ochag_embed::{DIM, E5Embedder, cosine};

/// Runs when a local copy of the model is available; CI without the model skips it.
#[test]
fn embeds_russian_texts_and_ranks_related_above_unrelated() {
    let Ok(dir) = std::env::var("OCHAG_MODEL_DIR") else {
        return;
    };
    let embedder = E5Embedder::from_dir(dir).expect("модель должна загружаться");
    let query = embedder
        .embed_query("как сервер хранит память на умбреле")
        .unwrap();
    assert_eq!(query.len(), DIM);
    let norm: f32 = query.iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!((norm - 1.0).abs() < 1e-4, "норма {norm}");

    let passages = [
        "Сервер памяти работает на Умбреле и хранит записи в SQLite в постоянном томе.",
        "Роутер Keenetic раздаёт гостевую сеть и перезагружается по расписанию.",
        "Правила агентов приходят при старте сессии из общего файла правил.",
    ]
    .map(str::to_owned);
    let vectors = embedder.embed_passages(&passages).unwrap();
    assert_eq!(vectors.len(), 3);
    let related = cosine(&query, &vectors[0]);
    let unrelated = cosine(&query, &vectors[1]);
    assert!(
        related > unrelated + 0.05,
        "related {related} vs unrelated {unrelated}"
    );
    eprintln!("смысловая близость: related={related:.3}, unrelated={unrelated:.3}");
}
