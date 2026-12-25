//! Commands whose work is done by a module of `std`, written in Umbrix; this only runs it:
//! `umbrix convertir-datos` passes data from one format to another with `std/datos`, and
//! `umbrix api` writes the client of an API with `std/openapi`.

use crate::program;
use std::path::Path;
use umbrix_eval::modules::Project;
use umbrix_eval::stdlib;

pub fn convert(args: &[String]) -> i32 {
    run("convertir-datos", "usar \"std/datos\"\ndatos_orden()\n", args)
}

pub fn api_client(args: &[String]) -> i32 {
    run("api", "usar \"std/openapi\"\nopenapi_orden()\n", args)
}

fn run(name: &str, code: &str, args: &[String]) -> i32 {
    stdlib::set_program_args(args.to_vec());
    match Project::load(name, code, Path::new(".")) {
        Ok(project) => program::run(name, &project, |_| {}),
        Err(e) => {
            program::print_errors(&e.sources, &e.errors);
            1
        }
    }
}
