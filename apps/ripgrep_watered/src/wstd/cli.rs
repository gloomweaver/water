// The part of `std/cli.water` that runs in the program. Its macro makes the rest, which is written out in `args.rs`.
use crate::rt::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fault {
    BadValue,
    Unknown,
    NoValue,    // nothing follows a flag that takes a value
    ExtraValue, // `--verbose=1`
}

#[derive(Debug)]
pub struct UsageErr {
    pub msg: Str,
    pub kind: Fault,
    pub flag: Str, // as it was given
    pub value: Str,
    pub reason: Str, // what is wrong with the value
}
pub fn usage(msg: Str) -> UsageErr {
    UsageErr {
        msg,
        kind: Fault::BadValue,
        flag: vec![],
        value: vec![],
        reason: vec![],
    }
}

// `A` is what the flags are read into. In Water, a `match` over the number of the entry does what `read` does here.
pub struct Spec<A> {
    pub names: &'static str, // `-p --port`, or nothing for an `arg`
    pub off: &'static str,
    pub value: bool,
    pub read: fn(&mut A, &Given) -> Result<(), UsageErr>,
}

pub struct Given {
    pub spec: Int,
    pub flag: Str,
    pub value: Str,
    pub off: bool,
}

#[derive(Default)]
pub struct Scanned {
    pub given: Vec<Given>,
    pub stop: Option<UsageErr>,
}

pub fn scan<A>(specs: &[Spec<A>], args: &[Str]) -> Scanned {
    let mut out = Scanned::default();
    let digits = specs.iter().any(|s| {
        text!(s.names, " ", s.off)
            .split_by(b" ")
            .iter()
            .any(|n| n.len() == 2 && is_digit(n[1]))
    });
    let mut flags = true;
    let mut i = 0;
    while i < args.n() {
        let a = &args[u(i)];
        i += 1;
        if flags && a == b"--" {
            flags = false;
        } else if flags && a.len() > 1 && a[0] == 45 && (digits || !is_digit(a[1])) {
            let long = a[1] == 45;
            let mut at = 1;
            while at < a.n() {
                let mut end = if long {
                    a.find(b"=").unwrap_or(a.n())
                } else {
                    at + 1
                };
                while !long && end < a.n() && a[u(end)] >= 128 && a[u(end)] < 192 {
                    end += 1;
                }
                let flag = if long {
                    a.cut(0, end).to_vec()
                } else {
                    text!("-", a.cut(at, end))
                };
                at = end;
                let Some(k) = specs
                    .iter()
                    .position(|s| has(s.names, &flag) || has(s.off, &flag))
                else {
                    out.stop = Some(UsageErr {
                        kind: Fault::Unknown,
                        flag: flag.clone(),
                        ..usage(text!("there is no `", flag, "`"))
                    });
                    return out;
                };
                let off = !has(specs[k].names, &flag);
                let mut given = Given {
                    spec: k as Int,
                    flag: flag.clone(),
                    value: vec![],
                    off,
                };
                if off || !specs[k].value {
                    if at < a.n() && a[u(at)] == 61 {
                        out.stop = Some(UsageErr {
                            kind: Fault::ExtraValue,
                            value: a.rest(at + 1).to_vec(),
                            flag: flag.clone(),
                            ..usage(text!("`", flag, "` takes no value"))
                        });
                        return out;
                    }
                } else if at < a.n() {
                    given.value = a.rest(if a[u(at)] == 61 { at + 1 } else { at }).to_vec();
                    at = a.n();
                } else if i < args.n() {
                    given.value = args[u(i)].clone();
                    i += 1;
                } else {
                    out.stop = Some(UsageErr {
                        kind: Fault::NoValue,
                        flag: flag.clone(),
                        ..usage(text!("`", flag, "` needs a value"))
                    });
                    return out;
                }
                out.given.push(given);
            }
        } else {
            let k = specs
                .iter()
                .position(|s| s.names.is_empty())
                .expect("a list for the rest");
            out.given.push(Given {
                spec: k as Int,
                flag: vec![],
                value: a.clone(),
                off: false,
            });
        }
    }
    out
}

fn has(names: &str, flag: &[u8]) -> bool {
    names.as_bytes().split_by(b" ").contains(&flag)
}

fn is_digit(c: u8) -> bool {
    c >= 48 && c <= 57
}

pub fn explained(e: UsageErr, given: &Given) -> UsageErr {
    UsageErr {
        msg: text!("`", given.flag, "`: ", e.msg),
        kind: Fault::BadValue,
        flag: given.flag.clone(),
        value: given.value.clone(),
        reason: e.msg,
    }
}
