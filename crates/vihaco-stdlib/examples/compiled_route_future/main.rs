// SPDX-FileCopyrightText: 2026 The vihaco Authors
// SPDX-License-Identifier: MIT

//! Application wiring. Loads an SST program and runs it on two backends.

mod backend;
mod machine;
mod program;
mod route;

use vihaco_stdlib::{Image, Loadable};

use backend::{
    Backend,
    simulator::{Timing, TimingProfile},
};
use machine::{Instruction, Machine, Record};
use route::{OutputTransfer, Validation};

fn simulator(stage_delay: u64, edge_delay: u64) -> Backend<Timing<Validation, OutputTransfer>> {
    Backend::new(Timing::new(stage_delay, edge_delay), 10)
}

fn run<T: TimingProfile>(
    image: Image<Instruction>,
    backend: &Backend<T>,
) -> eyre::Result<Loadable<Image<Instruction>, Machine>> {
    let mut loaded = Loadable::new(image, Machine::new(backend.device()));
    backend.execute(&mut loaded)?;
    Ok(loaded)
}

fn main() -> eyre::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("examples/compiled_route_future/jobs.sst")
        });
    let image = program::load(&std::fs::read_to_string(path)?)?;
    let simulated = simulator(3, 5);
    let immediate = Backend::new((), 0);
    let scheduled = run(image.clone(), &simulated)?;
    let direct = run(image, &immediate)?;
    let records: &[Record] = scheduled.machine().records();
    assert_eq!(records, direct.machine().records());
    println!(
        "records {records:?}, {} submissions, {} publications, immediate tick {}, simulator tick {}",
        scheduled.machine().submitted(),
        scheduled.machine().published(),
        immediate.tick(),
        simulated.tick()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use vihaco_runtime::HasProgram;

    const JOBS: &str = include_str!("jobs.sst");

    #[test]
    fn dispatch_runs_the_lowered_program_under_both_policies() -> eyre::Result<()> {
        let image = program::load(JOBS)?;
        let direct = Backend::new((), 0);
        let timed = simulator(3, 5);
        let scheduled = run(image.clone(), &timed)?;
        let immediate = run(image, &direct)?;
        let expected = [
            Record {
                publication: 1,
                sample: 42,
            },
            Record {
                publication: 2,
                sample: 28,
            },
        ];
        assert_eq!(scheduled.machine().records(), &expected);
        assert_eq!(immediate.machine().records(), &expected);
        assert_eq!(scheduled.machine().submitted(), 2);
        assert_eq!(scheduled.machine().published(), 2);
        assert!(scheduled.machine().program().is_halted());
        assert_eq!(scheduled.machine().program().pc(), 5);
        assert_eq!((direct.tick(), timed.tick()), (0, 30));
        Ok(())
    }

    #[test]
    fn generated_dispatch_accepts_other_program_instructions() -> eyre::Result<()> {
        let source = JOBS.replace(
            "execution::program::halt",
            "execution::program::const_u64 7\n    execution::program::halt",
        );
        let backend = Backend::new((), 0);
        let loaded = run(program::load(&source)?, &backend)?;
        assert!(loaded.machine().program().is_halted());
        assert_eq!(loaded.machine().program().pc(), 6);
        assert_eq!(loaded.machine().records().len(), 2);
        Ok(())
    }

    #[test]
    fn early_edge_delivery_still_waits_for_validation() -> eyre::Result<()> {
        let timed = simulator(8, 5);
        let loaded = run(program::load(JOBS)?, &timed)?;
        assert_eq!(loaded.machine().records().len(), 2);
        assert_eq!(timed.tick(), 36);
        Ok(())
    }

    #[test]
    fn a_profile_can_select_just_one_gate() -> eyre::Result<()> {
        use vihaco_runtime::route::Annotation;

        struct EdgeOnly;
        impl TimingProfile for EdgeOnly {
            const STAGE: Option<&'static str> = None;
            const EDGE: Option<&'static str> = OutputTransfer::STATIC_KEY;

            fn stage_delay(&self) -> u64 {
                0
            }
            fn edge_delay(&self) -> u64 {
                5
            }
        }

        let timed = Backend::new(EdgeOnly, 10);
        let loaded = run(program::load(JOBS)?, &timed)?;
        assert_eq!(loaded.machine().records().len(), 2);
        assert_eq!(timed.tick(), 30);
        Ok(())
    }

    #[test]
    fn fault_retains_the_origin_pc_and_stops_the_program() -> eyre::Result<()> {
        let source = JOBS.replace("run_job 21", "run_job -21");
        let backend = simulator(3, 5);
        let mut loaded = Loadable::new(program::load(&source)?, Machine::new(backend.device()));
        let fault = backend
            .execute(&mut loaded)
            .expect_err("validator should reject a negative sample");
        assert!(fault.to_string().contains("rejected sample -14"));
        assert_eq!(loaded.machine().program().pc(), 4);
        assert_eq!(loaded.machine().submitted(), 2);
        assert_eq!(loaded.machine().published(), 1);
        assert_eq!(
            loaded.machine().records(),
            &[Record {
                publication: 1,
                sample: 42
            }]
        );
        assert_eq!(backend.tick(), 28);
        Ok(())
    }
}
