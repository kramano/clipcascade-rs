//! Pure account lifecycle decisions called by the SQLite auth owner.
use vstd::prelude::*;

verus! {
/// Admin bootstrap is exempt; a finite cap counts every regular account.
pub fn can_create(admin: bool, count: u64, maximum: Option<u64>) -> (allowed: bool)
    ensures allowed == (admin || maximum.is_none() || count < maximum.unwrap()),
{
    if admin { true } else {
        match maximum { None => true, Some(cap) => count < cap }
    }
}

pub open spec fn known(t: Option<i64>) -> bool {
    t.is_some() && t.unwrap() > 0
}
pub open spec fn inactive(admin: bool, signup: Option<i64>, login: Option<i64>, cutoff: i64) -> bool {
    !admin && (if known(login) { login.unwrap() < cutoff }
        else { known(signup) && signup.unwrap() < cutoff })
}
/// Unknown age is retained; equality is active. No timestamp arithmetic occurs.
pub fn should_purge(admin: bool, signup: Option<i64>, login: Option<i64>, cutoff: i64) -> (purge: bool)
    ensures purge == inactive(admin, signup, login, cutoff),
        admin ==> !purge,
        !known(signup) && !known(login) ==> !purge,
{
    if admin { return false; }
    match login { Some(last) if last > 0 => return last < cutoff, _ => {} }
    match signup { Some(first) => first > 0 && first < cutoff, None => false }
}
}
