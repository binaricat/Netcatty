use super::*;

fn request(directory: &str, prefix: &str) -> PathListingRequest {
    PathListingRequest {
        directory: directory.into(),
        prefix: prefix.into(),
        cwd: None,
        folders_only: false,
        limit: 100,
    }
}

fn file(name: &str) -> (String, PathEntryKind) {
    (name.into(), PathEntryKind::File)
}

fn unexpected(_: PathListingRequest) -> BoxFuture<'static, Option<Rows>> {
    panic!("unexpected directory read")
}

#[tokio::test]
async fn full_listing_satisfies_concurrent_and_later_prefix_requests() {
    let cache = Listings::default();
    let connection: Arc<dyn Send + Sync> = Arc::new(());
    let owner = Arc::downgrade(&connection);
    let all = cache.read(owner.clone(), request("/tmp", ""), |_| {
        Box::pin(async {
            tokio::task::yield_now().await;
            Some(vec![file(".env"), file("File"), file("zebra")])
        })
    });
    let prefix = cache.read(owner.clone(), request("/tmp", "fi"), unexpected);
    let (rows, filtered) = tokio::join!(biased; all, prefix);
    assert_eq!(rows.len(), 3);
    assert!(filtered == [file("File")]);
    assert!(
        cache
            .read(owner.clone(), request("/tmp", "Z"), unexpected)
            .await
            == [file("zebra")]
    );
    let mut dirs = request("/tmp", "");
    dirs.folders_only = true;
    assert!(
        cache
            .read(owner.clone(), dirs, |_| Box::pin(async { Some(vec![]) }))
            .await
            .is_empty()
    );
    let replacement: Arc<dyn Send + Sync> = Arc::new(());
    let rows = cache
        .read(Arc::downgrade(&replacement), request("/tmp", ""), |_| {
            Box::pin(async { Some(vec![file("new")]) })
        })
        .await;
    assert!(rows == [file("new")]);
}

#[tokio::test]
async fn relative_paths_failures_and_truncated_results_do_not_mask_new_matches() {
    let cache = Listings::default();
    let connection: Arc<dyn Send + Sync> = Arc::new(());
    let owner = Arc::downgrade(&connection);
    for name in ["first", "second"] {
        let rows = cache
            .read(owner.clone(), request(".", ""), |_| {
                Box::pin(async move { Some(vec![file(name)]) })
            })
            .await;
        assert!(rows == [file(name)]);
    }
    let mut capped = request("~", "");
    capped.limit = 1;
    cache
        .read(owner.clone(), capped, |_| {
            Box::pin(async { Some(vec![file("a")]) })
        })
        .await;
    cache
        .read(owner.clone(), request("~", "z"), |_| {
            Box::pin(async { None })
        })
        .await;
    let fetch = |_| -> BoxFuture<'static, Option<Rows>> {
        Box::pin(async {
            tokio::task::yield_now().await;
            Some(vec![file("z")])
        })
    };
    let (a, b) = tokio::join!(biased;
        cache.read(owner.clone(), request("~", "z"), fetch),
        cache.read(owner.clone(), request("~", "Z"), unexpected)
    );
    assert!(a == [file("z")] && a == b);
}

#[tokio::test]
async fn listings_expire_and_evict_in_insertion_order() {
    let cache = Listings::default();
    let connection: Arc<dyn Send + Sync> = Arc::new(());
    let owner = Arc::downgrade(&connection);
    for (prefix, cap) in [("", 30), ("f", 60)] {
        for index in 0..=cap {
            cache
                .read(
                    owner.clone(),
                    request(&format!("/{prefix}{index}"), prefix),
                    |_| Box::pin(async { Some(vec![]) }),
                )
                .await;
        }
        let mut state = cache.0.lock();
        let entries = if prefix.is_empty() {
            &mut state.full
        } else {
            &mut state.filtered
        };
        assert_eq!(entries.len(), cap);
        assert_eq!(entries[0].directory, format!("/{prefix}1"));
        let expired = Instant::now() - TTL;
        entries[0].pending = async move { Some(Arc::new((expired, vec![]))) }
            .boxed()
            .shared();
        assert!(entries[0].pending.clone().now_or_never().is_some());
        assert!(
            state
                .lookup(&request(&format!("/{prefix}1"), prefix), prefix, 100)
                .is_none()
        );
    }
}
