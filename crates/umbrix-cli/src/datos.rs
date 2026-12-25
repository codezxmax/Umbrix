//! `umbrix convertir-datos`: passes data from one format to another. The work is done by
//! `std/datos`, written in Umbrix; this only runs it.

use crate::program;
use std::path::Path;
use umbrix_eval::modules::Project;
use umbrix_eval::stdlib;

const PROGRAM: &str = "usar \"std/datos\"\ndatos_orden()\n";

pub fn run(args: &[String]) -> i32 {
    stdlib::set_program_args(args.to_vec());
    match Project::load("convertir-datos", PROGRAM, Path::new(".")) {
        Ok(project) => program::run("convertir-datos", &project, |_| {}),
        Err(e) => {
            program::print_errors(&e.sources, &e.errors);
            1
        }
    }
}
