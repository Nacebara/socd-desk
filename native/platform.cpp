#include "shared.h"
#include <sddl.h>
extern "C" LRESULT CALLBACK rust_keyboard(int,WPARAM,LPARAM);
std::atomic<HWND> worker{},target{};
std::atomic<int> reason{Waiting},policy{Waiting},benchMode{-1};
std::atomic<uint64_t> configWord{Config().pack()},resets{},reinstalls{};
std::atomic<bool> testing{},scopeDirty{true};
std::atomic<int64_t> benchHook{};
std::atomic<bool> stopRequested{},priorityOK{true};
HWND ui=nullptr;
static_assert(std::atomic<uint64_t>::is_always_lock_free && std::atomic<HWND>::is_always_lock_free);
namespace {
HHOOK hook=nullptr;
HWND hw=nullptr;
BYTE scans[4]={30,32,17,31};
BYTE observed=0,rawHeld=0,seenRaw=0;
int status=Waiting,devices=0;
uint64_t packed=0;
bool session=true, suspended=false, desk=false, debt=false, fault=false;
uint64_t rawCount=0,hookCount=0,lastRaw=0,lastHook=0;
unsigned misses=0,mismatch=0;
uint64_t retryAt=0;
constexpr size_t Capacity=4096;
// Single writer. A sequence check rejects a snapshot that wrapped while UI copied.
std::array<std::atomic<int64_t>,Capacity> samples{};
std::atomic<uint64_t> sampleIndex{};
void record(int64_t delta) {
    auto i=sampleIndex.load(std::memory_order_relaxed);
    samples[i%Capacity].store(delta,std::memory_order_relaxed);
    sampleIndex.store(i+1,std::memory_order_release);
}
int indexOf(unsigned scan) {
    for(int i=0;i<4;i++) if(scans[i]==scan)return i;
    return -1;
}
BYTE downMask() {
    BYTE bits=0; HKL layout=GetKeyboardLayout(0);
    for(int i=0;i<4;i++){
        auto vk=MapVirtualKeyExW(scans[i],MAPVK_VSC_TO_VK_EX,layout);
        if(vk && GetAsyncKeyState(vk)&0x8000)bits|=BYTE(1<<i);
    }
    return bits;
}
void resetState(bool canSend) {
    auto mask=BYTE(observed|rawHeld|core_physical()|core_barrier()|downMask());
    debt=!core_reset(mask,canSend);
    ++resets;
    seenRaw=0;mismatch=0;
}
void syncState(bool hard=false) {
    bool accessible=inputDesktop()&&session&&!suspended;
    auto word=configWord.load();
    int next=policy.load();
    if(!accessible)next=Desktop;
    else if(devices!=1 && !testing.load())next=Multiple;
    else if(fault||!hook)next=Error;
    bool changed=scopeDirty.exchange(false);
    if(hard||changed||word!=packed||accessible!=desk||next!=status) {
        resetState(accessible && next!=Privilege);
        if(packed!=word){
            for(int i=0;i<4;i++)scans[i]=BYTE(word>>(8*i));
            core_config(word);packed=word;
            observed=rawHeld=0;seenRaw=0;
            debt=!core_reset(downMask(),accessible&&next!=Privilege);
        }
        desk=accessible; status=next;
    }
    if(debt && accessible && next!=Privilege)debt=!core_retry();
    reason.store(status==Ready && (debt||core_barrier()) ? ReleaseKeys:status);
}
int keyboardCount() {
    UINT n=0;
    if(GetRawInputDeviceList(nullptr,&n,sizeof(RAWINPUTDEVICELIST))!=0 || n>4096)return -1;
    std::vector<RAWINPUTDEVICELIST> list(n);
    auto got=GetRawInputDeviceList(list.data(),&n,sizeof(RAWINPUTDEVICELIST));
    if(got==UINT(-1))return -1;
    return int(std::count_if(list.begin(),list.begin()+got,[](auto x){return x.dwType==RIM_TYPEKEYBOARD;}));
}
void install(bool replace) {
    if(replace)++reinstalls;
    if(hook){
        if(!UnhookWindowsHookEx(hook) && GetLastError()!=ERROR_INVALID_HOOK_HANDLE){
            fault=true;retryAt=GetTickCount64()+3000;syncState(true);return;
        }
        hook=nullptr;
    }
    resetState(inputDesktop()&&session&&!suspended&&policy.load()!=Privilege);
    hook=SetWindowsHookExW(WH_KEYBOARD_LL,rust_keyboard,GetModuleHandleW(nullptr),0);
    fault=false;misses=0;lastRaw=rawCount;lastHook=hookCount;
    retryAt=GetTickCount64()+3000;
    syncState(true);
}
void raw(LPARAM lp) {
    RAWINPUT in{};UINT size=sizeof(in);
    if(GetRawInputData((HRAWINPUT)lp,RID_INPUT,&in,&size,sizeof(RAWINPUTHEADER))==UINT(-1)||
       in.header.dwType!=RIM_TYPEKEYBOARD||!in.header.hDevice)return;
    ++rawCount;
    const auto &k=in.data.keyboard;
    if(k.Flags&(RI_KEY_E0|RI_KEY_E1))return;
    int i=indexOf(k.MakeCode);if(i<0)return;
    auto bit=BYTE(1<<i);seenRaw|=bit;
    if(k.Flags&RI_KEY_BREAK){rawHeld&=~bit;core_clear_bit(i);}else rawHeld|=bit;
}
void watchdog(){
    syncState();
    if(!desk || testing.load())return;
    if(rawCount!=lastRaw && lastHook==hookCount)++misses;
    else if(hookCount!=lastHook)misses=0;
    lastRaw=rawCount;lastHook=hookCount;
    if((!hook || misses>=2)&&GetTickCount64()>=retryAt){install(true);return;}
    // Only affirmative raw evidence and a sustained disagreement prompt recovery.
    if(status==Ready && (core_physical() & seenRaw & ~rawHeld)) {
        if(++mismatch>=2){observed &= BYTE(~(seenRaw&~rawHeld));resetState(true);}
    } else mismatch=0;
}
LRESULT CALLBACK proc(HWND h,UINT m,WPARAM w,LPARAM l){
    switch(m){
    case WM_INPUT: raw(l);break;
    case WM_INPUT_DEVICE_CHANGE: devices=keyboardCount();syncState(true);break;
    case WM_WTSSESSION_CHANGE:
        if(w==WTS_SESSION_LOCK||w==WTS_CONSOLE_DISCONNECT||w==WTS_REMOTE_DISCONNECT)session=false;
        if(w==WTS_SESSION_UNLOCK||w==WTS_CONSOLE_CONNECT||w==WTS_REMOTE_CONNECT)session=true;
        syncState(true);return 0;
    case WM_POWERBROADCAST:
        if(w==PBT_APMSUSPEND)suspended=true;
        if(w==PBT_APMRESUMEAUTOMATIC||w==PBT_APMRESUMESUSPEND){suspended=false;install(true);}
        syncState(true);return TRUE;
    case Reconcile: if(w==2)fault=false;syncState(w!=0);return 0;
    case Recreate: install(true);return 0;
    case WM_TIMER:if(stopRequested.load())PostMessageW(h,Stop,0,0);else watchdog();return 0;
    case Stop:
        status=Off;resetState(inputDesktop() && session && !suspended && policy.load()!=Privilege);
        if(hook){UnhookWindowsHookEx(hook);hook=nullptr;}
        PostQuitMessage(0);return 0;
    }
    return DefWindowProcW(h,m,w,l);
}
}
static_assert(sizeof(KBDLLHOOKSTRUCT)==24 && offsetof(KBDLLHOOKSTRUCT,dwExtraInfo)==16);
extern "C" int admit_key(unsigned scan,bool up) noexcept {
    ++hookCount;
    int i=indexOf(scan);
    if(i<0)return -1;
    if(up)observed&=BYTE(~(1<<i));
    else {
        if(!(observed&(1<<i)))seenRaw&=BYTE(~(1<<i));
        observed|=BYTE(1<<i);
    }
    if(status!=Ready || debt || scopeDirty.load() || policy.load()!=Ready) {
        if(up)core_clear_bit(i);return -1;
    }
    if(GetForegroundWindow()!=target.load()){scopeDirty.store(true);return -1;}
    return i;
}
extern "C" void bad_input() noexcept {
    fault=true;status=Error;reason.store(Error);PostMessageW(hw,Reconcile,1,0);
}
extern "C" int64_t qpc() noexcept {return tick();}
extern "C" void elapsed_ticks(int64_t v) noexcept {record(v);}
extern "C" void fixture_tick(int64_t v) noexcept {benchHook.store(v,std::memory_order_relaxed);}
int64_t tick(){LARGE_INTEGER t{}; QueryPerformanceCounter(&t);return t.QuadPart;}
namespace {
template<size_t N> uint32_t sendEdges(const int16_t* edges,uint32_t count){
    INPUT data[N]{};
    for(unsigned i=0;i<count;i++){
        data[i].type=INPUT_KEYBOARD;
        data[i].ki.wScan=WORD(abs(int(edges[i])));
        data[i].ki.dwFlags=KEYEVENTF_SCANCODE|(edges[i]<0?KEYEVENTF_KEYUP:0);
        data[i].ki.dwExtraInfo=Own;
    }
    return SendInput(count,data,sizeof(INPUT));
}
}
extern "C" uint32_t deliver(const int16_t* edges,uint32_t count){
    if(count<=2)return sendEdges<2>(edges,count);
    return count<=128?sendEdges<128>(edges,count):0;
}
uint64_t sampleCursor(){return sampleIndex.load(std::memory_order_acquire);}
std::vector<int64_t> sampleSince(uint64_t begin){
    auto end=sampleCursor();begin=std::max(begin,end-std::min(end,uint64_t(Capacity)));
    std::vector<int64_t> v;
    for(auto i=begin;i<end;i++)v.push_back(samples[i%Capacity].load());
    return v;
}
std::wstring timing(){
    auto end=sampleIndex.load(std::memory_order_acquire);
    if(!end)return L"—";
    auto n=(std::min)(end,uint64_t(Capacity));
    std::vector<int64_t> v; v.reserve(size_t(n));double sum=0;
    for(auto i=end-n;i<end;i++){auto x=samples[i%Capacity].load();v.push_back(x);sum+=x;}
    if(sampleIndex.load()!=end)return L"…";
    std::sort(v.begin(),v.end());LARGE_INTEGER f;QueryPerformanceFrequency(&f);
    double unit=1e6/f.QuadPart;wchar_t buf[160];
    swprintf_s(buf,L"n=%llu   avg %.2f   p99 %.2f   max %.2f µs",(unsigned long long)n,sum/n*unit,v[(99*n+99)/100-1]*unit,v.back()*unit);
    return buf;
}
std::wstring pathOf(DWORD pid){
    HANDLE p=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid);if(!p)return {};
    std::wstring path(32768,L'\0');DWORD n=DWORD(path.size());
    BOOL ok=QueryFullProcessImageNameW(p,0,path.data(),&n);CloseHandle(p);
    if(!ok)return {};path.resize(n);return path;
}
int level(DWORD pid){
    HANDLE p=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,pid),t=nullptr;
    if(!p)return -1;
    BOOL ok=OpenProcessToken(p,TOKEN_QUERY,&t);CloseHandle(p);if(!ok)return -1;
    alignas(void*) BYTE data[512];DWORD size=0;int result=-1;
    if(GetTokenInformation(t,TokenIntegrityLevel,data,sizeof(data),&size)){
        auto sid=reinterpret_cast<TOKEN_MANDATORY_LABEL*>(data)->Label.Sid;
        result=int(*GetSidSubAuthority(sid,*GetSidSubAuthorityCount(sid)-1));
    }
    CloseHandle(t);return result;
}
bool inputDesktop(){
    HDESK d=OpenInputDesktop(0,FALSE,DESKTOP_READOBJECTS);
    if(!d)return false;
    wchar_t a[128]{},b[128]{};DWORD len;
    bool ok=GetUserObjectInformationW(d,UOI_NAME,a,sizeof(a),&len)&&
      GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()),UOI_NAME,b,sizeof(b),&len)&&!_wcsicmp(a,b);
    CloseDesktop(d);return ok;
}
void hookThread(){
    WNDCLASSW c{};c.lpfnWndProc=proc;c.hInstance=GetModuleHandleW(nullptr);c.lpszClassName=L"SocdWorker";
    if(!RegisterClassW(&c)){reason=Error;return;}
    hw=CreateWindowExW(WS_EX_TOOLWINDOW,c.lpszClassName,L"",WS_POPUP,0,0,0,0,nullptr,nullptr,c.hInstance,nullptr);
    if(!hw){reason=Error;return;}
    RAWINPUTDEVICE rid{1,6,RIDEV_INPUTSINK|RIDEV_DEVNOTIFY,hw};
    bool rawOK=RegisterRawInputDevices(&rid,1,sizeof(rid))!=0;
    devices=rawOK?keyboardCount():-1;
    bool wts=WTSRegisterSessionNotification(hw,NOTIFY_FOR_THIS_SESSION)!=0;
    if(!SetTimer(hw,1,250,nullptr) || (!wts&&!testing.load()) || !rawOK){
        reason=Error;if(wts)WTSUnRegisterSessionNotification(hw);DestroyWindow(hw);return;
    }
    DWORD task=0;HANDLE mm=nullptr;int variant=benchMode.load();
    if(testing.load()&&variant==1)priorityOK=SetThreadPriority(GetCurrentThread(),THREAD_PRIORITY_ABOVE_NORMAL)!=0;
    if(testing.load()&&variant==2){mm=AvSetMmThreadCharacteristicsW(L"Games",&task);priorityOK=mm!=nullptr;}
    install(false);worker.store(hw);
    MSG msg{};while(GetMessageW(&msg,nullptr,0,0)>0){TranslateMessage(&msg);DispatchMessageW(&msg);}
    worker.store(nullptr);if(hook)UnhookWindowsHookEx(hook);
    WTSUnRegisterSessionNotification(hw);if(mm)AvRevertMmThreadCharacteristics(mm);DestroyWindow(hw);
}
