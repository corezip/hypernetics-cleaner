//! Informe de solo lectura en la terminal: mide el análisis real y lista lo que se ofrecería limpiar.
use cleaner_core::{disk, guard::Policy, rules, scan, system};
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    let home = std::env::home_dir().unwrap();
    let mut roots = vec![home.clone()];
    roots.extend(["/Applications", "/Library", "/opt/homebrew"].map(PathBuf::from));
    let t = Instant::now();
    let s = scan::scan(&roots, &Default::default()).unwrap();
    println!("{} archivos, {}, sin permiso {}, {:?}", s.files, disk::human(s.total()), s.denied, t.elapsed());
    println!("guardado: {}", disk::human(serde_json::to_vec(&s).unwrap().len() as u64));
    for r in &s.roots {
        println!("  {:>9} {}", disk::human(r.size), r.name);
        for c in r.children.iter().take(8) {
            println!("     {:>9} {}", disk::human(c.size), c.name);
        }
    }
    let t = Instant::now();
    let policy = Policy::new(&home, system::icloud_synced()).unwrap();
    let mut found = rules::find(&policy, &s);
    println!("reglas: {:?}", t.elapsed());
    found.extend(rules::find_external(&policy));
    println!("externas: {:?}", t.elapsed());
    rules::order(&mut found);
    for f in &found {
        println!("[{}] {:>9} {} ({}) {}", f.risk.label(), disk::human(f.size()), f.title, f.items.len(), f.note.as_deref().unwrap_or(""));
        for i in f.items.iter().take(6) {
            println!("        {:>9} {}", disk::human(i.size), i.label);
        }
    }
    let t = Instant::now();
    let items = found.iter().filter(|f| f.risk <= rules::Risk::Review).flat_map(|f| f.items.clone()).collect();
    let (ok, bad) = cleaner_core::clean::prepare(&policy, items);
    println!("revisión de {} elementos: {:?}; rechazados: {bad:?}", ok.len(), t.elapsed());
}
