//! Lógica de Hypernetics Cleaner, sin interfaz. Todo borrado pasa por [`clean`],
//! que valida cada ruta con [`guard`] justo antes de actuar.

pub mod advisor;
pub mod apps;
pub mod clean;
pub mod disk;
pub mod dups;
pub mod guard;
pub mod kind;
pub mod rules;
pub mod scan;
pub mod system;
pub mod treemap;
