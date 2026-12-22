//! Pure logic of the squad's leader and judge turns (task 3.3, design 12b.4.3): the omp
//! print-mode argv and output reading, the live reader, the Claude Code and agy turn outcomes and
//! the engine order. Ports of `squadRunner.ts`, `claudeTurnRunner.ts` and `agyTurnRunner.ts`.

pub mod omp;
pub mod turn;

#[cfg(test)]
mod omp_tests;
#[cfg(test)]
mod turn_tests;
