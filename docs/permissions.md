# Capabilities and Permissions

Error groups, and capabilities inside structs. The syntax is in [syntax.md](syntax.md).
`[choice]` marks decisions that could have gone another way.

## Error groups

```water
error FsError:
  path: Str       # every member has this
  Denied
  NotFound
  Other:
    msg: Str      # only this one has it

let text = fs.read(path) else(err):
  return "" if err is FsError.NotFound
  io.eprint("cannot read {err.path}")
  return err
```

* **Form:** A line with a type is a field that every member has. A bare name, or a name with a block of fields, is a member. An `error` with only fields stays what it is. Groups are one level deep, and only a member can be made: `FsError.Denied(path: path)`.
* **Meaning:** Each member is an error type of its own, and `FsError` is the name for all of them. So `?`, `else(err)`, `is` and `match` need no rules of their own: `x is FsError` matches any member, `match` can take single ones and then the rest, and a function may promise less with `-> Str | FsError.NotFound`.
* **In memory** it is the same as any union. The fields that all have stand in the same place, so `err.path` reads them directly.
* A member with one field can be made without its name: `MailError.Transport(err)`.

## Capabilities inside structs

```water
cap Mailer:
  fn send(to: Str, body: Str) -> () | MailError

struct SmtpMailer:
  private net: cap Net.limit(connect: "smtp.postmarkapp.com:587")
  private log: cap Log

  fn new(net: cap Net.limit(connect: "smtp.postmarkapp.com:587"), log: cap Log) -> SmtpMailer:
    SmtpMailer(net: net, log: log)

impl Mailer for SmtpMailer:
  fn send(self, to: Str, body: Str) -> () | MailError:
    self.log.info("sending to {to}")
    smtp.send(self.net, to, body) else(err):
      return MailError.Transport(err)
```

* **`private`** fields can be read, taken apart and set only in the module that declares the struct (`E128`). `[choice]` So other modules need a function such as `new`. `fields_of` is an error there. The code of a macro counts as part of the module that uses the macro. `==` still compares every field, and `str` leaves private ones out: `SmtpMailer(tag: 3, ..)`.
* **`impl CAP for STRUCT:`** gives the operations of a capability. It has to have all of them, and each takes `self` first. Then a value of the struct can be passed where `cap CAP` is wanted, and can be given to `with`. An implementation stands in the module of the struct. There cannot be one for a root capability.
* **A struct that holds a capability is held to the rules of a capability.** It cannot go into a list, a map or a channel, cannot be a `var` or `inout`, and cannot be captured by a function value, except directly in `scope.spawn`. It can be a `let`, a parameter, a field, a member of a union, and a result. A field cannot hold a `Scope`, and gets one capability, not a bundle.
* **Returning one:** It may only hold capabilities that came in through the parameters, because these are still there after the return. If it holds a handler from a `with` in the function itself, it is an error (`E105`). A result counts as holding every capability that was passed to its call. The same rule applies to the value of a block or an arm.
* **A struct as a capability** has to last as long as what keeps it. `App(mail: SmtpMailer.new(...))` in a `let` is an error if the mailer would end with the statement; give it a `let` of its own first.
* **Domain limits** are ordinary functions: `fn limit(self, repo: Str) -> RepoCap`.
* **Bundling:** A plain struct with `cap` fields works like any other. `+` stays the short form that also fills in arguments.
