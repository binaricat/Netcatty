use super::global_rows::{Locations, Row, Target};
use super::*;
use netcatty_ui::overlay::NcConfirmDialog;
use std::cell::Cell;
use std::collections::{BTreeSet, HashSet};


mod title_progress;
mod view;
mod menus_and_actions;

pub(crate) use view::Action;
pub(crate) use view::*;
pub(crate) use menus_and_actions::*;
#[allow(unused_imports)]
use self::{view::*, menus_and_actions::*};
