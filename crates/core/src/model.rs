//! The one shared vocabulary. Every recorder (Windows ETL, Linux ftrace) produces a `Trace`,
//! the engine turns a `Trace` + `Stall` into a `Verdict`, every screen only shows a `Verdict`.
use std::collections::HashMap;

/// Nanoseconds on the recording's own monotonic clock.
pub type Ns = u64;
pub type Tid = u32;
pub type Pid = u32;
/// Index into `Trace::strings`.
pub type Str = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    /// Taken off the processor while it still wanted to run.
    Runnable,
    Wait(Why),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// Chose to sleep for a time.
    Sleep,
    /// Uninterruptible / disk style wait.
    Io,
    PageIn,
    /// Lock, event, message, reply from another program: cannot be told apart from the event alone.
    Object,
    /// Waits in a queue for its next job (a worker of a pool), or for the next question (a server). Mostly at rest, but no
    /// proof of it: a program that works with a queue also gets the answers of disk, network and others through it.
    Queue,
    /// Has asked another program and waits for its reply.
    Reply,
    /// Waits for messages of its windows, or for the answer of another window. Everybody can wake it: a mouse that moves
    /// ends such a wait as well as the answer it is waiting for.
    Window,
    /// Waits until a page of memory is free. Threads of the system itself rest like this all the time, on a healthy computer
    /// too (measured): only for a program's own thread is it a sign that memory is short.
    NoMemory,
    /// May not compute, because the system rations its processor time. No proof when missing: with a real ration it did not
    /// appear in our first measurement on Windows.
    Quota,
    /// Waits for a lock inside the system. Only a thread hands it over; the clock may wake the waiting one to look again.
    Lock,
    Exited,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waker {
    Thread(Tid),
    /// Woken from interrupt context, and the recording does not say by what: timer, disk or network.
    Interrupt,
    /// The clock: a sleep ended or a wait ran into its time limit.
    Timer,
    /// Woken while this driver's routine was running (network card, disk, USB ...).
    Driver(Str),
    /// Data from the network arrived for this very program at that moment, and that is what woke the thread. Recorded, not guessed.
    Network,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Switch { cpu: u16, prev: Tid, next: Tid, off: Off, next_prio: i16 },
    Wake { target: Tid, by: Waker },
    IoStart { id: u64, tid: Tid, dev: u32, bytes: u32, write: bool, file: Option<Str> },
    IoDone { id: u64, dev: u32 },
    /// A page had to be read back from disk; the event time is the end.
    HardFault { tid: Tid, took: Ns, file: Option<Str> },
    /// Interrupt or deferred routine of a driver; the event time is the end.
    Driver { cpu: u16, took: Ns, module: Str },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    pub t: Ns,
    pub kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thread {
    pub pid: Pid,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Process {
    pub name: String,
    pub path: Option<String>,
    pub parent: Pid,
}

/// Which files' code a thread was in while it waited or worked. Only recorded once a freeze lasts, for the frozen program.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    /// When it was taken. The stack of a wait comes with the switch that ends it and holds for the whole wait.
    pub t: Ns,
    pub tid: Tid,
    /// The call into Windows, "NtDelayExecution". Empty = it was computing, or the name is not known.
    pub call: Str,
    /// Whole paths, from the inside out, each file once in a row; Windows' own files included.
    pub modules: Vec<Module>,
    /// False: the outer end is missing.
    pub complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Module {
    pub file: Str,
    pub part_of: PartOf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartOf {
    Windows,
    /// It lies in the folder of the program that has it loaded, or is the program itself.
    TheProgram,
    /// Somebody else put it there: an input method, a right-click entry, a hook.
    Others,
    /// The same, but programs that have nothing to do with the frozen one have it loaded as well, or nobody could look.
    /// Such a file may only stand between a program and Windows and pass every call on (sandbox, overlay, protection):
    /// then what looks like its waiting is the program's own.
    Everywhere,
}

/// Windows refused a file to a thread because another program has it open, and said who that is.
/// Only recorded if the thread was refused again after Windows had been asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub tid: Tid,
    /// The first and the last refusal seen.
    pub from: Ns,
    pub to: Ns,
    pub file: Str,
    /// The only program that had it open.
    pub holder: Pid,
}

/// How much memory a program had to itself when the freeze was looked at, and a while before.
#[derive(Clone, Debug, PartialEq)]
pub struct MemoryUse {
    pub pid: Pid,
    pub name: String,
    /// Bytes nobody else can use.
    pub now: u64,
    /// The same at the last note before the freeze. `None`: it was not there yet, or nobody took a note.
    pub before: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Trace {
    /// Sorted by time.
    pub events: Vec<Event>,
    pub threads: HashMap<Tid, Thread>,
    pub processes: HashMap<Pid, Process>,
    /// When a program was started, on the clock of the events. 0: it was there before the recording began. Missing: nobody
    /// knows. A number that was given to a second program belongs to the last one.
    pub started: HashMap<Pid, Ns>,
    pub strings: Vec<String>,
    /// Sorted by time. Empty: nobody looked, which proves nothing.
    pub stacks: Vec<Stack>,
    pub refused: Vec<Refused>,
    /// All programs, in no order. Shows who grew, never who is guilty. A program that has ended is missing.
    pub memory: Vec<MemoryUse>,
    /// The least memory that was free around the freeze, and all the computer has, in bytes. `None`: nobody looked, and
    /// then pages read back from ordinary files prove no shortage: every program that starts reads its own files that way.
    pub free: Option<(u64, u64)>,
    /// When memory was last short, however long ago. A reason for doubt, never one to name somebody.
    pub last_short: LastShort,
    pub cpus: u16,
    /// Events the system could not record. Above zero the engine must lower its confidence.
    pub lost: u64,
}

/// When memory was last short, as seen by whoever watched it. An old program can pay for a shortage long after it: its memory
/// may have been compressed or put on the disk, and getting it back looks like its own work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LastShort {
    /// Nobody watched.
    #[default]
    Unknown,
    /// Watched for this long before the freeze, and it never was.
    NotFor(Ns),
    /// The last shortage ended this long before the freeze began. 0: it was not over yet.
    Ago(Ns),
}

/// "This thread should have answered between these two moments and did not."
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stall {
    pub victim: Tid,
    pub from: Ns,
    pub to: Ns,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Culprit {
    /// Another program, all its processes with the same executable counted together.
    Program { name: String, pid: Pid },
    /// The program that froze did it to itself: nobody else may be blamed.
    Itself,
    /// A part of somebody else's inside the program that froze: an input method, a right-click entry, a hook.
    AddOn { module: String },
    Driver { module: String },
    /// The disk was slow although nobody was hammering it.
    SlowDisk { dev: u32 },
    /// Not enough memory: pages had to be fetched back. `biggest`: the one that clearly took most of it lately, told as a
    /// fact and not as an accusation.
    Memory { biggest: Option<String> },
    /// Waiting for something outside this computer.
    Network,
    /// The operating system itself (kernel worker with no program behind it).
    System,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum How {
    TookProcessor,
    FloodedDisk,
    HeldLock,
    KeptHelperBusy,
    SlowAnswer,
    AteMemory,
    DriverHeldCpu,
    OwnWork,
    OwnWait,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sure {
    /// Shown as "not sure"; never names a program in the headline.
    Unsure,
    Likely,
    Certain,
}

/// One step of the chain: `who` waited for / was displaced by `on` for `took`.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub who: String,
    pub on: String,
    pub how: How,
    pub took: Ns,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub culprit: Culprit,
    pub how: How,
    pub sure: Sure,
    /// From the frozen program down to the culprit.
    pub chain: Vec<Link>,
    /// Everybody's share of the frozen time, largest first; sums to at most the stall length.
    pub shares: Vec<(Culprit, Ns)>,
    pub took: Ns,
}
