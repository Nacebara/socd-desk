// Win64 SDK KBDLLHOOKSTRUCT. The native build checks the SDK size and offset.
use std::sync::atomic::{AtomicU8, Ordering};
use crate::runtime::core_edge;

#[repr(C)]
struct Key { vk: u32, scan: u32, flags: u32, time: u32, extra: usize }
const _: () = assert!(std::mem::size_of::<Key>() == 24);
const FIXTURE: usize = 0x534f434454455354;
static FLAGS: AtomicU8 = AtomicU8::new(0);

#[link(name = "user32")]
extern "system" { fn CallNextHookEx(h: isize, code:i32, wp:usize, lp:isize)->isize; }
extern "C" {
    fn admit_key(scan:u32, up:bool)->i32;
    fn bad_input();
    fn qpc()->i64;
    fn elapsed_ticks(ticks:i64);
    fn fixture_tick(ticks:i64);
}
#[no_mangle]
pub extern "C" fn hook_flags(measure:bool, fixture:bool) {
    FLAGS.store(measure as u8 | ((fixture as u8)<<1), Ordering::Release);
}

#[no_mangle]
pub unsafe extern "system" fn rust_keyboard(code:i32, wp:usize, lp:isize)->isize {
    let pass = || CallNextHookEx(0,code,wp,lp);
    if code != 0 {return pass();}
    let flags=FLAGS.load(Ordering::Acquire);
    let measure=flags & 1 != 0;
    let start=if measure {qpc()} else {0};
    let key=&*(lp as *const Key);
    let fixture=flags & 2 != 0 && key.extra==FIXTURE;
    let mut handled=false;
    if key.flags & 1 == 0 && (key.flags & 0x10 == 0 || fixture) {
        let up=key.flags & 0x80 != 0;
        let index=admit_key(key.scan,up);
        if index>=0 {
            if fixture {fixture_tick(if measure {start} else {qpc()});}
            let action=core_edge(index as u32,up);
            if action<0 {bad_input();}
            handled=action>0;
        }
    }
    let result=if handled {1} else {pass()};
    if measure {elapsed_ticks(qpc()-start);}
    result
}
