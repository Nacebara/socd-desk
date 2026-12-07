#include "shared.h"
#include <iomanip>
namespace {
struct Receipt { int edge; int64_t at; };
std::vector<Receipt> received;
bool interference=false;
LRESULT CALLBACK recvProc(HWND h,UINT m,WPARAM w,LPARAM l){
    if(m==WM_KEYDOWN||m==WM_KEYUP||m==WM_SYSKEYDOWN||m==WM_SYSKEYUP){
        auto tag=ULONG_PTR(GetMessageExtraInfo());
        if(tag!=Own && tag!=Fixture){interference=true;return 0;}
        auto at=tick();int scan=int((l>>16)&255);
        received.push_back({(m==WM_KEYUP||m==WM_SYSKEYUP)?-scan:scan,at});return 0;
    }
    return DefWindowProcW(h,m,w,l);
}
void pump(int ms){
    auto until=GetTickCount64()+ms;MSG m{};
    do{
        while(PeekMessageW(&m,nullptr,0,0,PM_REMOVE)){TranslateMessage(&m);DispatchMessageW(&m);}
        if(GetTickCount64()>=until)break;
        MsgWaitForMultipleObjects(0,nullptr,FALSE,1,QS_ALLINPUT);
    }while(true);
}
struct Times {std::vector<int64_t> total,fromHook;};
bool step(HWND h,int edge,std::initializer_list<int> want,Times* sample){
    if(interference||GetForegroundWindow()!=h)return false;
    pump(0);if(!received.empty())return false;
    benchHook=0;
    INPUT e{};e.type=INPUT_KEYBOARD;e.ki.wScan=WORD(abs(edge));e.ki.dwExtraInfo=Fixture;
    e.ki.dwFlags=KEYEVENTF_SCANCODE|(edge<0?KEYEVENTF_KEYUP:0);
    int64_t start=tick();if(SendInput(1,&e,sizeof(e))!=1)return false;
    auto deadline=GetTickCount64()+200;
    // Poll the receiving message queue on the test UI thread only.
    while(received.size()<want.size()&&GetTickCount64()<deadline&&GetForegroundWindow()==h){
        pump(0);
        if(received.size()<want.size())MsgWaitForMultipleObjects(0,nullptr,FALSE,5,QS_ALLINPUT);
    }
    pump(want.size()?0:3);
    if(received.size()!=want.size()||interference||GetForegroundWindow()!=h)return false;
    size_t i=0;for(int key:want)if(received[i++].edge!=key)return false;
    if(sample&&!received.empty()){
        auto end=received.back().at;sample->total.push_back(end-start);
        auto hookAt=benchHook.load();if(hookAt)sample->fromHook.push_back(end-hookAt);
    }received.clear();return true;
}
void row(std::ofstream& f,const char* name,const char* metric,std::vector<int64_t> v){
    if(v.empty())return;std::sort(v.begin(),v.end());double sum=0;for(auto x:v)sum+=x;
    LARGE_INTEGER hz;QueryPerformanceFrequency(&hz);double us=1e6/hz.QuadPart;
    f<<name<<","<<metric<<","<<v.size()<<","<<sum/v.size()*us<<","<<v[(99*v.size()+99)/100-1]*us<<","<<v.back()*us<<"\n";
}
}
int selftest(const std::wstring& file,int variant){
    std::ofstream out(std::filesystem::path(file),std::ios::trunc);
    if(!out)return 2;
    out<<"variant,"<<variant<<"\ncase,metric,n,mean_us,p99_us,max_us\n";
    if(variant==3&&!SetPriorityClass(GetCurrentProcess(),ABOVE_NORMAL_PRIORITY_CLASS)){out<<"ERROR,priority\n";return 2;}
    testing=true;benchMode=variant;hook_flags(true,true);
    WNDCLASSW c{};c.lpfnWndProc=recvProc;c.hInstance=GetModuleHandleW(nullptr);c.lpszClassName=L"SocdFixture";
    if(!RegisterClassW(&c))return 2;
    HWND old=GetForegroundWindow();
    HWND h=CreateWindowExW(WS_EX_LAYERED|WS_EX_TOOLWINDOW,c.lpszClassName,L"SOCD Desk selftest",WS_POPUP,
        0,0,32,32,nullptr,nullptr,c.hInstance,nullptr);
    if(!h)return 2;
    SetLayeredWindowAttributes(h,0,0,LWA_ALPHA);ShowWindow(h,SW_SHOW);SetForegroundWindow(h);SetFocus(h);pump(80);
    if(GetForegroundWindow()!=h){out<<"SKIP,no interactive foreground window\n";DestroyWindow(h);return 3;}
    for(int vk:{'A','D','W','S'})if(GetAsyncKeyState(vk)&0x8000){
        out<<"SKIP,movement key held\n";DestroyWindow(h);return 3;}
    bool ok=true;std::thread thread;
    for(int phase=0;phase<3&&ok;phase++){
        if(phase==1){
            target=h;policy=Ready;scopeDirty=true;thread=std::thread(hookThread);
            for(int i=0;i<200 && (!worker.load()||reason.load()!=Ready);i++)pump(5);
            if(!worker.load()||reason.load()!=Ready||!priorityOK.load()){ok=false;break;}
        }
        Times t;auto cursor=sampleCursor();
        for(int i=0;i<220&&ok;i++){
            if(i==20)cursor=sampleCursor();
            Times* keep=i>=20?&t:nullptr;
            if(phase<2)ok=step(h,30,{30},keep)&&step(h,-30,{-30},nullptr);
            else ok=step(h,30,{30},nullptr)&&step(h,32,{-30,32},keep)&&step(h,-32,{-32,30},nullptr)&&step(h,-30,{-30},nullptr);
        }
        if(ok){auto name=phase==0?"baseline":phase==1?"pass":"swap";
            row(out,name,"source_to_window",t.total);row(out,name,"hook_to_window",t.fromHook);if(phase)row(out,name,"callback",sampleSince(cursor));}
    }
    if(ok)ok=step(h,17,{17},nullptr)&&step(h,31,{-17,31},nullptr)&&
        step(h,-17,{},nullptr)&&step(h,-31,{-31},nullptr);
    stopRequested=true;
    if(thread.joinable()){
        if(auto wh=worker.load())PostMessageW(wh,Stop,0,0);
        thread.join();
    }
    if(GetForegroundWindow()==h) {
        const int16_t ups[]={-30,-32,-17,-31};deliver(ups,4);pump(5);
        if(old)SetForegroundWindow(old);
    }
    DestroyWindow(h);
    out<<(ok?"PASS\n":"FAIL,event delivery, priority, focus or user input\n");
    return ok?0:1;
}
extern "C" int desktop_main(){
    int argc=0;auto argv=CommandLineToArgvW(GetCommandLineW(),&argc);
    if(!argv)return 2;std::vector<std::wstring> args(argv,argv+argc);LocalFree(argv);
    if(args.size()==3&&args[1]==L"--wait-parent"){
        DWORD pid=wcstoul(args[2].c_str(),nullptr,10);if(!pid)return 2;
        HANDLE p=OpenProcess(SYNCHRONIZE,FALSE,pid);
        if(p){auto r=WaitForSingleObject(p,10000);CloseHandle(p);if(r!=WAIT_OBJECT_0)return 2;}
    }
    HANDLE mutex=CreateMutexW(nullptr,FALSE,L"Local\\SOCDDesk.v2");
    if(!mutex||GetLastError()==ERROR_ALREADY_EXISTS){
        MessageBoxW(nullptr,L"SOCD Desk уже запущен / already running.",L"SOCD Desk",MB_OK);if(mutex)CloseHandle(mutex);return 2;}
    int rc=2;
    try {
        if(args.size()>=2&&args[1]==L"--selftest"){
            int variant=0;
            if(args.size()==5&&args[3]==L"--priority"){
                if(args[4]==L"above")variant=1;else if(args[4]==L"mmcss")variant=2;
                else if(args[4]==L"process-above")variant=3;else if(args[4]!=L"normal")variant=-1;
            }else if(args.size()>3)variant=-1;
            if(variant>=0)rc=selftest(args.size()>2?args[2]:L"selftest.csv",variant);
        }else if(args.size()==1||(args.size()==3&&args[1]==L"--wait-parent"))rc=runUI();
    }catch(const std::exception&){MessageBoxW(nullptr,L"Ошибка запуска или конфигурации / Startup or configuration error.",L"SOCD Desk",MB_ICONERROR);}
    CloseHandle(mutex);return rc;
}
