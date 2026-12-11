    if let Ok(count) = std::env::var("PLAYBACK_COST_REPLAYS") {
        let images = program::load(PLAYBACK)?;
        for _ in 0..count.parse::<usize>()? {
            let backend = Backend::new();
            backend.run(images.clone())?;
            std::hint::black_box(backend.trace());
        }
        return Ok(());
    }
