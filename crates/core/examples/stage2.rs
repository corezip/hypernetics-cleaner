//! Informe de solo lectura: apps con sus restos, y duplicados.
use cleaner_core::{apps, disk::human, dups, guard::Policy, system};
use std::time::Instant;

fn main() {
    let policy = Policy::new(&std::env::home_dir().unwrap(), system::icloud_synced()).unwrap();
    let t = Instant::now();
    for a in apps::find(&policy, None) {
        println!("{}{:>9} {} {:?} {:?}", if a.unused() { "* " } else { "  " }, human(a.size), a.name, a.usage, a.status);
        for (i, m) in &a.leftovers {
            println!("        {:>9} {:?} {}", human(i.size), m, i.label);
        }
    }
    println!("apps: {:?}", t.elapsed());
    let t = Instant::now();
    let g = dups::find(&policy, &Default::default()).unwrap();
    println!("{} grupos, {}, {:?}", g.len(), human(g.iter().map(|g| g.reclaimable()).sum()), t.elapsed());
    for g in g.iter().take(6) {
        println!("{} x{} -> {}", human(g.size), g.copies.len(), human(g.reclaimable()));
        for c in g.copies.iter().take(4) {
            println!("      {}", c.path.display());
        }
    }
}
