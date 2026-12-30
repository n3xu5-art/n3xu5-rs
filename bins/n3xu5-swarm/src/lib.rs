//! The swarm add-on (`docs/design/SWARM.md` §16). Two processes, so that the one which talks to strangers can do almost
//! nothing:
//!
//! - **The keeper** ([`keeper`]) is what a n3xu5 app starts. It reads the choices of the owner and looks at the computer:
//!   the network, the power, the time. It has no connection to anybody.
//! - **The worker** ([`node`] or [`get`]) runs only while the keeper says that it may. It gets one [`order`] and is in a
//!   closed box ([`closed`]) from its first moment. When anything changes, the keeper ends it and starts a new one.

pub mod closed;
pub mod get;
pub mod keeper;
pub mod node;
pub mod order;
pub mod system;
