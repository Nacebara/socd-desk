// Accessed only from the hook thread. Snapshot copies leave no Rust borrow
// alive across SendInput (which can reenter a low-level keyboard hook).
use std::cell::Cell;
use crate::engine::{Pair, Plan};

#[cfg(not(test))]
extern "C" { fn deliver(edges: *const i16, count: u32) -> u32; }
#[cfg(test)]
unsafe fn deliver(edges: *const i16, count: u32) -> u32 {
    mock::output(std::slice::from_raw_parts(edges, count as usize))
}
#[derive(Clone, Copy)]
struct Worker {
    pairs: [Pair;2], scans: [u8;4], modes: [u8;2], barrier: u8,
    debt: u128,
}
thread_local! {
    static WORK: Cell<Worker> = const { Cell::new(Worker {
        pairs:[Pair {state:0};2], scans:[30,32,17,31], modes:[1,1],
        barrier:0, debt:0
    }) };
}

// Only uncertain releases are retained after API failures, never replay a down.
fn flush(w: &mut Worker) -> bool {
    let mut batch = [0i16; 128];
    let mut n=0;
    let mut left=w.debt;
    while left!=0 {
        let i=left.trailing_zeros();
        batch[n]=-(i as i16); n+=1; left &= left-1;
    }
    if n==0 {return true;}
    let sent=unsafe {deliver(batch.as_ptr(),n as u32)} as usize;
    for &edge in batch.iter().take(sent.min(n)) {w.debt &= !(1u128<<(-edge as u32));}
    sent==n
}

#[no_mangle] pub extern "C" fn core_physical() -> u8 {
    let w=WORK.get(); w.pairs[0].physical() | (w.pairs[1].physical()<<2)
}
#[no_mangle] pub extern "C" fn core_barrier() -> u8 { WORK.get().barrier }
#[no_mangle] pub extern "C" fn core_clear_bit(i:u32) {
    if i<4 {let mut w=WORK.get();w.barrier &= !(1<<i);WORK.set(w);}
}
#[no_mangle] pub extern "C" fn core_reset(mask:u8, allow_send:bool) -> bool {
    let mut w=WORK.get();
    for g in 0..2 {
        let releases=w.pairs[g].reset(w.modes[g]);
        for side in 0..2 {
            if releases & (1<<side)!=0 {w.debt |= 1u128<<w.scans[g*2+side];}
        }
    }
    w.barrier=mask;
    let ok=allow_send && flush(&mut w);
    WORK.set(w);
    ok
}
#[no_mangle] pub extern "C" fn core_retry() -> bool {
    let mut w=WORK.get(); let ok=flush(&mut w);WORK.set(w);ok
}
#[no_mangle] pub extern "C" fn core_config(word:u64) {
    let mut w=WORK.get();
    for i in 0..4 {w.scans[i]=((word>>(8*i))&127) as u8;}
    for g in 0..2 {w.modes[g]=((word>>(32+2*g))&3) as u8;}
    WORK.set(w);
}
// 0 = pass, 1 = suppress, -1 = injection failure and disarm. The native
// prefilter passes only configured scan indices. No heap or UI callback here.
#[no_mangle] pub extern "C" fn core_edge(index:u32, up:bool) -> i32 {
    std::panic::catch_unwind(|| process_edge(index,up)).unwrap_or(-1)
}
fn process_edge(index:u32, up:bool) -> i32 {
    if index>=4 {return 0;}
    let i=index as usize; let g=i/2;
    let mut w=WORK.get();
    if w.barrier!=0 {
        if up {w.barrier &= !(1<<i);} else {w.barrier |= 1<<i;}
        WORK.set(w);return 0;
    }
    let old=w.pairs[g];
    let action=w.pairs[g].next(i%2,up,w.modes[g]);
    match action {
        Plan::Pass => {WORK.set(w);0}
        Plan::Eat => {WORK.set(w);1}
        Plan::Emit{release,press} => {
            let mut edges=[0i16;2];let mut n=0;
            for (bits,sign) in [(release,-1i16),(press,1i16)] {
                for side in 0..2 {
                    if bits & (1<<side)!=0 {edges[n]=sign*i16::from(w.scans[g*2+side]);n+=1;}
                }
            }
            WORK.set(w);
            let sent=unsafe {deliver(edges.as_ptr(),n as u32)} as usize;
            if sent==n {return 1;}
            // The input that triggered this transition will pass through. Clear
            // both possible output states at the next safe recovery boundary.
            for s in 0..2 {
                let possible=old.output(w.modes[g]) | w.pairs[g].output(w.modes[g]) | (1<<(i%2));
                if possible & (1<<s)!=0 {w.debt |= 1u128<<w.scans[g*2+s];}
            }
            WORK.set(w);-1
        }
    }
}

#[cfg(test)]
mod mock {
    use super::*;
    use std::cell::RefCell;
    thread_local! {
        static LIMIT: Cell<usize> = const { Cell::new(usize::MAX) };
        static DOWN: Cell<u128> = const { Cell::new(0) };
        static BATCHES: RefCell<Vec<Vec<i16>>> = const { RefCell::new(Vec::new()) };
    }
    fn delivered(edge:i16) {
        let bit=1u128<<edge.unsigned_abs();
        DOWN.set(if edge>0 {DOWN.get()|bit} else {DOWN.get()&!bit});
    }
    pub fn output(edges:&[i16])->u32{
        BATCHES.with(|b|b.borrow_mut().push(edges.to_vec()));
        let count=LIMIT.get().min(edges.len());
        for &edge in &edges[..count]{delivered(edge);}
        count as u32
    }
    fn key(i:u32,up:bool)->i32{
        let result=core_edge(i,up);
        if result<=0 {
            let code=[30,32,17,31][i as usize];
            delivered(if up{-code}else{code});
        }
        result
    }
    fn init(){
        LIMIT.set(usize::MAX);
        core_reset(0,true);
        core_config(30|(32<<8)|(17<<16)|(31<<24)|(1<<32)|(1<<34));
        DOWN.set(0);BATCHES.with(|b|b.borrow_mut().clear());
    }
    #[test] fn missing_release_and_desktop_debt(){
        init();key(0,false);key(1,false);
        assert_eq!(DOWN.get(),1<<32);
        assert!(!core_reset(3,false));   // Physical release missed on another desktop.
        assert_eq!(DOWN.get(),1<<32);
        assert!(core_retry()); assert_eq!(DOWN.get(),0);
        key(1,true);key(0,true);assert_eq!(core_barrier(),0);
        key(0,false);assert_eq!(DOWN.get(),1<<30);
    }
    #[test] fn partial_send_and_independent_axes(){
        for n in [0,1] {
            init();key(0,false);key(2,false);
            LIMIT.set(n);assert_eq!(key(1,false),-1);
            core_reset(7,false);LIMIT.set(usize::MAX);assert!(core_retry());
            assert_eq!(DOWN.get(),0);
            BATCHES.with(|b| assert_eq!(b.borrow()[0],vec![-30,32]));
        }
    }
    #[test] fn repeat_and_inactive_release(){
        init();key(0,false);key(1,false);assert_eq!(key(0,false),1);
        assert_eq!(key(0,true),1);key(1,true);
        BATCHES.with(|b|assert_eq!(b.borrow().len(),1));
        assert_eq!(DOWN.get(),0);
    }
}
