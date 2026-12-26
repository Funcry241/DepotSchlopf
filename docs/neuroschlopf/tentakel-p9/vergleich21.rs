fn client21(
    core: Shared,
    c: u64,
    size: u64,
    cap: u64,
    total: u64,
    modus: u64,
    trigger: Option<mpsc::Sender<()>>,
) -> (u128, u64, u64, u64, u128, u128) {
    let t = Instant::now();
    let mut first = None;
    let mut loads = 0;
    let mut attempts = 0;
    let mut done = 0;
    let mut trigger = trigger;
    let mut pause = 10;
    let mut last = 0;
    let mut maxgap = 0;
    // Eine reine Statusleitung je Client beim ersten Abgleich aufbauen.
    let mut reader = None;
    while done < total {
        assert!(t.elapsed() < Duration::from_secs(5));
        attempts += 1;
        let job = c * 10000 + attempts;
        let mut l = line(&core, job);
        let r = l.aufruf([21, c, job, c + 10, size, 0, 0, pause]).unwrap();
        if r[0] == 2 {
            drop(l);
            thread::sleep(Duration::from_millis(pause));
            if modus > 0 {
                pause = (pause + 10).min(40);
            }
            continue;
        }
        assert_eq!(r[0], 0);
        let limit = cap;
        pause = 10;
        if let Some(tx) = trigger.take() {
            tx.send(()).unwrap();
        }
        let m = Model::new();
        assert_eq!(
            l.aufruf([22, c, job, m.0.id() as u64, 0, 0, 0, 0]).unwrap()[0],
            0
        );
        thread::sleep(Duration::from_millis(40));
        loads += 1;
        for n in 1..=limit.min(total - done) {
            let ms = 30;
            let grant = l.aufruf([23, c, job, n, 200, 100, 0, 0]).unwrap();
            assert_eq!(grant[0], 0);
            let now = t.elapsed().as_micros();
            first.get_or_insert(now);
            if n == 1 && last > 0 {
                maxgap = maxgap.max(now - last);
            }
            assert_eq!(l.aufruf([24, c, job, n, 0, 0, 0, 0]).unwrap()[0], 0);
            thread::sleep(Duration::from_millis(ms));
            assert_eq!(l.aufruf([25, c, job, n, 0, 0, 0, 0]).unwrap()[0], 0);
            done += 1;
            last = t.elapsed().as_micros();
        }
        assert_eq!(l.aufruf([26, c, job, 2, l.sitzung, 0, 0, 0]).unwrap()[0], 0);
        drop(m);
        let until = Instant::now() + FRIST;
        let status = reader.get_or_insert_with(|| {
            let (x, y) = pipes();
            let service = core.clone();
            thread::spawn(move || peer(y, 90000 + c, 77, service).unwrap());
            Statusleitung(Leitung::open(READ_ONLY, || Ok(x)).unwrap())
        });
        assert_eq!(l.generation, status.generation());
        assert_ne!(l.sitzung, status.0.sitzung);
        loop {
            let r = status.status_v1(c, Some(job)).unwrap();
            assert_eq!(r.auftragsstatus, Some("abgeschlossen"));
            assert_eq!(r.ergebnis_verfuegbar, Some(true));
            if r.ressourcen_frei == Some(true) {
                break;
            }
            assert!(Instant::now() < until);
            thread::sleep(Duration::from_millis(2));
        }
    }
    (
        first.unwrap(),
        loads,
        attempts,
        done,
        maxgap,
        t.elapsed().as_micros(),
    )
}
#[test]
fn vergleich21() {
    for n in 0..20 {
        for i in 0..6 {
            let k = (i + n) % 6;
            let size = if k / 2 == 0 { 3000 } else { 6000 };
            let count = if k / 2 == 2 { 4 } else { 2 };
            let modus = (k % 2) as u64;
            let d = Dir::new();
            let core = service(&d);
            let a = core.clone();
            let b = core.clone();
            let (tx, rx) = mpsc::channel();
            let second = thread::spawn(move || {
                rx.recv().unwrap();
                client21(b, 2, size, 2, count, 0, None)
            });
            let start = Instant::now();
            let first = thread::spawn(move || client21(a, 1, size, 2, 6, modus, Some(tx)));
            let u = first.join().unwrap();
            let v = second.join().unwrap();
            let time = start.elapsed().as_micros();
            assert_eq!((u.3, v.3), (6, count));
            assert_eq!(core.lock().unwrap().book.pending(1), 0);
            println!(
                "DATA,{modus},{n},{size},{count},{},{time},{},{},{},{},{}",
                v.0,
                u.1 + v.1,
                u.2,
                v.2,
                v.4,
                v.5
            );
        }
    }
}
