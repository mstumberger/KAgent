//! The escape tests of the sandbox of checks (workflows.md sections 23.9 and 23.11, security work). Each writes a harmless script into
//! a temporary task folder (a linked git worktree of a temporary repository) and runs it as a check through the engine's runner and
//! the real `bwrap` of this machine, with a FAKE home folder in a temporary folder standing for the owner's (never the real one). Every
//! script ends within seconds and writes a few bytes. Not here, on purpose (the owner's rule for this machine): a fork bomb and a memory
//! hog. Where the sandbox is not available these tests print one line and stop; with `KAGENT_IT_SANDBOX=1` they fail instead.

mod escape;
mod rig;
mod unexpanded;
mod worker;
