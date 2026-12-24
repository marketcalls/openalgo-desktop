//! The app between starts (ARCH-03, PLATFORM-05): what quitting leaves
//! unwatched, what it waits for, and what is redone after the computer
//! slept.
//!
//! | Module | What lives there |
//! | --- | --- |
//! | `drain` | what a quit waits for: the orders on their way, with one deadline between their owners |
//! | `quit` | what quitting now would leave unwatched, in the words the trader confirms, and the one-check-at-a-time gate the window's close goes through |
//! | `wake` | a wake noticed from the gap between the wall clock and the monotonic one, and what a sleep leaves stale, redone |

pub(crate) mod drain;
pub mod quit;
pub mod wake;
