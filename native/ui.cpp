#include "shared.h"
#include "ids.h"
#include <shlobj.h>
#include <tlhelp32.h>
#include <set>
#include <charconv>
namespace fs=std::filesystem;
namespace {
Config cfg,draft;
std::wstring ini,exe,selected;
bool lastExternalPrivilege=false;
bool dark=false,broken=false,hotOK=false,trayOK=false;
HBRUSH bg=nullptr; int capture=-1; UINT taskbar=0;
HWINEVENTHOOK focusEvent=nullptr,desktopEvent=nullptr;
const wchar_t* tr(const wchar_t* ru,const wchar_t* en){return cfg.english?en:ru;}
void warn(const wchar_t* s){MessageBoxW(ui,s,L"SOCD Desk",MB_ICONWARNING|MB_OK);}
std::wstring value(HWND h,int id){
    HWND field=GetDlgItem(h,id);int n=GetWindowTextLengthW(field);
    std::wstring s(n+1,L'\0');GetWindowTextW(field,s.data(),n+1);s.resize(n);return s;
}
std::vector<std::wstring> lines(const std::wstring& s){
    std::wistringstream in(s);std::vector<std::wstring> v;std::wstring t;
    while(std::getline(in,t)){if(!t.empty()&&t.back()==L'\r')t.pop_back();if(!t.empty())v.push_back(t);}
    return v;
}
bool permittedScan(int k){
    return k>=2 && k<=0x58 && k!=0x1d && k!=0x2a && k!=0x36 && k!=0x38 && k!=0x45 && k!=0x46;
}
bool valid(const Config& c){
    std::set<int> keys;
    for(auto k:c.keys)if(!permittedScan(k)||!keys.insert(k).second)return false;
    if(c.modes[0]>2||c.modes[1]>2||!LOBYTE(c.hot)||!(HIBYTE(c.hot)&7)||(HIBYTE(c.hot)&~7))return false;
    if(c.apps.size()>12000)return false;
    for(const auto& p:lines(c.apps))if(!fs::path(p).is_absolute() || p.find(L'|')!=p.npos)return false;
    return true;
}
bool readConfig(){
    if(!fs::exists(ini))return true;
    if(fs::file_size(ini)>50000)return false;
    wchar_t text[16384]{};
    auto get=[&](const wchar_t*k){return GetPrivateProfileStringW(L"config",k,L"!",text,16384,ini.c_str());};
    Config c; if(!get(L"values"))return false;
    std::wistringstream in(text);int vals[12]{};
    for(auto &x:vals)if(!(in>>x))return false;
    std::wstring extra;if(in>>extra)return false;
    for(int i=0;i<4;i++){if(vals[i]<1||vals[i]>127)return false;c.keys[i]=BYTE(vals[i]);}
    for(int i=0;i<2;i++){if(vals[4+i]<0||vals[4+i]>2)return false;c.modes[i]=BYTE(vals[4+i]);}
    if(vals[6]<0||vals[6]>65535)return false;c.hot=WORD(vals[6]);
    for(int i=7;i<=10;i++)if(vals[i]<0||vals[i]>1)return false;
    if(vals[11]!=1)return false;
    c.enabled=vals[7]!=0;c.english=vals[8]!=0;c.beep=vals[9]!=0;c.diagnostics=vals[10]!=0;
    get(L"apps");if(wcscmp(text,L"!")==0)return false;
    c.apps=text;std::replace(c.apps.begin(),c.apps.end(),L'|',L'\n');
    if(!valid(c))return false;cfg=c;return true;
}
bool persist(){
    std::wstring apps=cfg.apps;apps.erase(std::remove(apps.begin(),apps.end(),L'\r'),apps.end());
    std::replace(apps.begin(),apps.end(),L'\n',L'|');
    std::wostringstream o;o<<wchar_t(0xfeff)<<L"[config]\r\nvalues=";
    for(auto k:cfg.keys)o<<int(k)<<L' ';for(auto m:cfg.modes)o<<int(m)<<L' ';
    o<<cfg.hot<<L' '<<cfg.enabled<<L' '<<cfg.english<<L' '<<cfg.beep<<L' '<<cfg.diagnostics<<L" 1\r\napps="<<apps<<L"\r\n";
    auto content=o.str(),tmp=ini+L".tmp";
    {std::ofstream f(fs::path(tmp),std::ios::binary|std::ios::trunc);
     f.write((const char*)content.data(),std::streamsize(content.size()*sizeof(wchar_t)));f.close();if(!f)return false;}
    return MoveFileExW(tmp.c_str(),ini.c_str(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)!=0;
}
const wchar_t* runKey=L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
bool autoOn(){
    wchar_t v[32768]{};DWORD n=sizeof(v);
    return RegGetValueW(HKEY_CURRENT_USER,runKey,L"SOCD Desk",RRF_RT_REG_SZ,nullptr,v,&n)==ERROR_SUCCESS
        && v==L"\""+exe+L"\"";
}
bool autoSet(bool on){
    if(autoOn()==on)return true;
    if(!on){auto r=RegDeleteKeyValueW(HKEY_CURRENT_USER,runKey,L"SOCD Desk");return r==ERROR_SUCCESS||r==ERROR_FILE_NOT_FOUND;}
    auto v=L"\""+exe+L"\"";
    return RegSetKeyValueW(HKEY_CURRENT_USER,runKey,L"SOCD Desk",REG_SZ,v.c_str(),DWORD((v.size()+1)*2))==ERROR_SUCCESS;
}
bool bind(WORD k){
    UINT m=MOD_NOREPEAT;auto f=HIBYTE(k);
    if(f&HOTKEYF_ALT)m|=MOD_ALT;if(f&HOTKEYF_CONTROL)m|=MOD_CONTROL;if(f&HOTKEYF_SHIFT)m|=MOD_SHIFT;
    hotOK=RegisterHotKey(ui,1,m,LOBYTE(k))!=0;return hotOK;
}
std::wstring statusText(){
    switch(reason.load()){
    case Off:return tr(L"Выключено",L"Disabled");
    case Ready:return tr(L"Работает",L"Active");
    case Privilege:return tr(L"Пауза: права целевого процесса выше или неизвестны",L"Paused: higher or unknown target integrity");
    case Multiple:return tr(L"Пауза: требуется один источник клавиатурного Raw Input",L"Paused: one keyboard endpoint required");
    case Desktop:return tr(L"Пауза: сеанс или рабочий стол недоступен",L"Paused: unavailable desktop/session");
    case ReleaseKeys:return tr(L"Отпустите клавиши пары; при необходимости нажмите и отпустите их",L"Release pair keys; tap and release if needed");
    case Error:return tr(L"Ошибка ввода. Выключите и включите после проверки",L"Input error. Check, then toggle off and on");
    default:
        if(lastExternalPrivilege)return tr(L"Ожидание. Предыдущее окно: права выше или неизвестны",L"Waiting. Last target: higher or unknown integrity");
        return tr(L"Ждёт целевое окно",L"Waiting for target");
    }
}
void statusBar(){
    static std::wstring previousStatus,previousStats,sampleText;
    static uint64_t cursor=UINT64_MAX;
    auto s=statusText();
    if(s!=previousStatus){SetDlgItemTextW(ui,STATUS,s.c_str());previousStatus=s;}
    auto samples=sampleCursor();
    if(samples!=cursor){sampleText=timing();if(sampleText!=L"…")cursor=samples;}
    auto stats=sampleText+L"\r\n"+tr(L"Сбросы ",L"Resets ")+std::to_wstring(resets.load())+
        tr(L"   Переустановки ",L"   Reinstall attempts ")+std::to_wstring(reinstalls.load());
    if(previousStats!=stats){SetDlgItemTextW(ui,STATS,stats.c_str());previousStats=stats;}
}
void theme(HWND h){
    DWORD light=1,size=4;RegGetValueW(HKEY_CURRENT_USER,L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",L"AppsUseLightTheme",RRF_RT_REG_DWORD,nullptr,&light,&size);
    dark=!light&&!highContrast();BOOL d=dark;DwmSetWindowAttribute(h,20,&d,sizeof(d));
    EnumChildWindows(h,[](HWND child,LPARAM)->BOOL{
        SetWindowTheme(child,dark?L"DarkMode_Explorer":nullptr,nullptr);return TRUE;
    },0);
    RedrawWindow(h,nullptr,nullptr,RDW_INVALIDATE|RDW_ALLCHILDREN);
}
void refresh(){
    draft=cfg;
    auto txt=[&](int i,const wchar_t*r,const wchar_t*e){SetDlgItemTextW(ui,i,tr(r,e));};
    txt(ENABLED,L"Включено",L"Enabled");txt(LABEL1,L"Пара 1",L"Pair 1");txt(LABEL2,L"Пара 2",L"Pair 2");
    txt(LABEL3,L"Переключать сочетанием",L"Toggle shortcut");
    txt(LABEL4,L"Приложения · полный путь в строке, пусто = везде",L"Apps · one full path per line, empty = global");
    txt(CHOOSE,L"Выбрать…",L"Pick…");txt(STARTUP,L"Автозапуск",L"Start at sign-in");
    txt(BEEP,L"Звук",L"Toggle sound");txt(DIAG,L"Измерять время обработки",L"Measure hook processing time");
    txt(ADMIN,L"От администратора…",L"Restart elevated…");txt(SAVE,L"Применить",L"Apply");
    for(int i=0;i<4;i++){wchar_t k[80]{};GetKeyNameTextW(cfg.keys[i]<<16,k,80);SetDlgItemTextW(ui,KEY1+i,k);}
    for(int i=0;i<2;i++){auto combo=GetDlgItem(ui,MODE1+i);ComboBox_ResetContent(combo);
        for(auto s:{tr(L"Выкл",L"Off"),tr(L"Последняя нажатая",L"Last pressed"),tr(L"Нейтраль",L"Neutral")})ComboBox_AddString(combo,s);
        ComboBox_SetCurSel(combo,cfg.modes[i]);}
    auto langs=GetDlgItem(ui,LANG);ComboBox_ResetContent(langs);ComboBox_AddString(langs,L"Русский");ComboBox_AddString(langs,L"English");ComboBox_SetCurSel(langs,cfg.english);
    std::wstring paths;for(auto &p:lines(cfg.apps)){if(!paths.empty())paths+=L"\r\n";paths+=p;}
    SetDlgItemTextW(ui,APPS,paths.c_str());SendDlgItemMessageW(ui,HOT,HKM_SETHOTKEY,cfg.hot,0);
    for(auto entry:{std::pair<int,bool>{ENABLED,cfg.enabled},{STARTUP,autoOn()},{BEEP,cfg.beep},{DIAG,cfg.diagnostics}})
        CheckDlgButton(ui,entry.first,entry.second?BST_CHECKED:BST_UNCHECKED);
    EnableWindow(GetDlgItem(ui,ADMIN),level(GetCurrentProcessId())<SECURITY_MANDATORY_HIGH_RID);
    statusBar();theme(ui);
}
void notifyIcon(DWORD what){
    NOTIFYICONDATAW n{};n.cbSize=sizeof(n);n.hWnd=ui;n.uID=1;n.uFlags=NIF_MESSAGE|NIF_ICON|NIF_TIP;n.uCallbackMessage=Tray;
    n.hIcon=LoadIconW(GetModuleHandleW(nullptr),MAKEINTRESOURCEW(reason.load()==Ready?ICON_APP:ICON_PAUSE));auto s=L"SOCD Desk · "+statusText();
    wcsncpy_s(n.szTip,s.c_str(),_TRUNCATE);BOOL ok=Shell_NotifyIconW(what,&n);
    if(what==NIM_ADD)trayOK=ok!=FALSE;
}
void visible(){refresh();ShowWindow(ui,SW_SHOWNORMAL);SetForegroundWindow(ui);}
void toggle(){
    cfg.enabled=!cfg.enabled;publish(true);
    if(!persist())warn(tr(L"Не удалось сохранить настройки",L"Could not save settings"));
    if(cfg.beep)MessageBeep(cfg.enabled?MB_OK:MB_ICONEXCLAMATION);
    CheckDlgButton(ui,ENABLED,cfg.enabled?BST_CHECKED:BST_UNCHECKED);
    if(auto h=worker.load())PostMessageW(h,Reconcile,2,0);
}
INT_PTR CALLBACK pickProc(HWND h,UINT m,WPARAM w,LPARAM){
    if(m==WM_INITDIALOG){
        SetWindowTextW(h,tr(L"Запущенные приложения",L"Running applications"));
        HANDLE snap=CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0);
        std::set<std::wstring> paths;
        if(snap!=INVALID_HANDLE_VALUE){PROCESSENTRY32W e{sizeof(e)};if(Process32FirstW(snap,&e))do{
            auto p=pathOf(e.th32ProcessID);if(!p.empty())paths.insert(p);
        }while(Process32NextW(snap,&e));CloseHandle(snap);}
        for(auto&p:paths)SendDlgItemMessageW(h,LIST,LB_ADDSTRING,0,(LPARAM)p.c_str());
        SendDlgItemMessageW(h,LIST,LB_SETHORIZONTALEXTENT,1400,0);theme(h);return TRUE;
    }
    if(m==WM_CLOSE || (m==WM_COMMAND&&LOWORD(w)==IDCANCEL)){EndDialog(h,0);return TRUE;}
    if(m==WM_COMMAND&&(LOWORD(w)==IDOK||(LOWORD(w)==LIST&&HIWORD(w)==LBN_DBLCLK))){
        auto i=SendDlgItemMessageW(h,LIST,LB_GETCURSEL,0,0);
        if(i!=LB_ERR){auto n=SendDlgItemMessageW(h,LIST,LB_GETTEXTLEN,i,0);if(n>=0){
            selected.assign(n+1,0);SendDlgItemMessageW(h,LIST,LB_GETTEXT,i,(LPARAM)selected.data());selected.resize(n);EndDialog(h,1);}}
        return TRUE;
    }return FALSE;
}
void apply(){
    for(int i=0;i<2;i++)draft.modes[i]=BYTE(ComboBox_GetCurSel(GetDlgItem(ui,MODE1+i)));
    draft.hot=WORD(SendDlgItemMessageW(ui,HOT,HKM_GETHOTKEY,0,0));draft.apps=value(ui,APPS);
    draft.english=ComboBox_GetCurSel(GetDlgItem(ui,LANG))==1;
    draft.enabled=IsDlgButtonChecked(ui,ENABLED)==BST_CHECKED;draft.beep=IsDlgButtonChecked(ui,BEEP)==BST_CHECKED;
    draft.diagnostics=IsDlgButtonChecked(ui,DIAG)==BST_CHECKED;
    if(!valid(draft)){warn(tr(L"Проверьте сочетание с модификатором, разные скан-коды и полные пути.",L"Check shortcut modifiers, distinct scan codes and full paths."));return;}
    if(cfg.hot!=draft.hot||!hotOK){auto old=cfg.hot;UnregisterHotKey(ui,1);if(!bind(draft.hot)){bind(old);warn(tr(L"Сочетание занято",L"Shortcut unavailable"));return;}}
    if(!autoSet(IsDlgButtonChecked(ui,STARTUP)==BST_CHECKED)){warn(tr(L"Не удалось изменить автозапуск",L"Could not change startup"));}
    bool reenable=!cfg.enabled && draft.enabled;
    cfg=draft;if(!persist())warn(tr(L"Настройки действуют только сейчас: запись не удалась",L"Applied only in memory: write failed"));
    publish(true);if(reenable){if(auto h=worker.load())PostMessageW(h,Reconcile,2,0);}
    refresh();
}
void elevate(){
    auto arg=L"--wait-parent "+std::to_wstring(GetCurrentProcessId());
    SHELLEXECUTEINFOW s{sizeof(s)};s.lpVerb=L"runas";s.lpFile=exe.c_str();s.lpParameters=arg.c_str();s.hwnd=ui;s.nShow=SW_SHOWNORMAL;
    if(ShellExecuteExW(&s)){PostQuitMessage(0);}
    else if(GetLastError()!=ERROR_CANCELLED)warn(tr(L"Перезапуск не удался",L"Relaunch failed"));
}
void CALLBACK event(HWINEVENTHOOK,DWORD e,HWND,LONG,LONG,DWORD,DWORD){
    if(e==EVENT_SYSTEM_DESKTOPSWITCH){resetAsync();if(auto h=worker.load())PostMessageW(h,Recreate,0,0);}
    PostMessageW(ui,Focus,0,0);
}
INT_PTR CALLBACK dialog(HWND h,UINT m,WPARAM w,LPARAM l){
    if(m==WM_INITDIALOG){ui=h;return TRUE;}
    if(taskbar&&m==taskbar){notifyIcon(NIM_ADD);return TRUE;}
    switch(m){
    case WM_TIMER:{
        publish(false);static int previous=-1;int now=reason.load();
        if(previous!=now){notifyIcon(NIM_MODIFY);previous=now;}
        if(IsWindowVisible(h))statusBar();return TRUE;}
    case Focus:publish(false);return TRUE;
    case WM_SETTINGCHANGE:case WM_THEMECHANGED:theme(h);return TRUE;
    case WM_CTLCOLORSTATIC:case WM_CTLCOLORDLG:case WM_CTLCOLOREDIT:case WM_CTLCOLORLISTBOX:
        if(dark){SetTextColor((HDC)w,RGB(242,242,242));SetBkColor((HDC)w,RGB(35,35,35));return (INT_PTR)bg;}break;
    case WM_HOTKEY:toggle();return TRUE;
    case WM_CLOSE:capture=-1;ShowWindow(h,SW_HIDE);return TRUE;
    case WM_ENDSESSION:if(w){resetAsync();PostQuitMessage(0);}return TRUE;
    case WM_ACTIVATE:if(LOWORD(w)==WA_INACTIVE&&capture>=0){capture=-1;refresh();}break;
    case Tray:
        if(l==WM_LBUTTONUP){visible();return TRUE;}
        if(l==WM_RBUTTONUP){HMENU menu=CreatePopupMenu();AppendMenuW(menu,MF_STRING,1,cfg.enabled?tr(L"Выключить",L"Disable"):tr(L"Включить",L"Enable"));
            AppendMenuW(menu,MF_STRING,2,tr(L"Настройки",L"Settings"));AppendMenuW(menu,MF_STRING,3,tr(L"Выход",L"Exit"));
            POINT p;GetCursorPos(&p);SetForegroundWindow(h);int cmd=TrackPopupMenu(menu,TPM_RETURNCMD|TPM_RIGHTBUTTON,p.x,p.y,0,h,nullptr);
            DestroyMenu(menu);if(cmd==1)toggle();if(cmd==2)visible();if(cmd==3)PostQuitMessage(0);return TRUE;}break;
    case WM_COMMAND:{
        int id=LOWORD(w);
        if(id==IDCANCEL){ShowWindow(h,SW_HIDE);capture=-1;return TRUE;}
        if(id>=KEY1&&id<=KEY4&&HIWORD(w)==BN_CLICKED){capture=id-KEY1;SetDlgItemTextW(h,id,tr(L"Клавиша…",L"Press…"));return TRUE;}
        if(id==SAVE){apply();return TRUE;}if(id==ADMIN){elevate();return TRUE;}
        if(id==CHOOSE){if(DialogBoxParamW(GetModuleHandleW(nullptr),MAKEINTRESOURCEW(D_PICK),h,pickProc,0)==1){
            auto s=value(h,APPS);if(!s.empty())s+=L"\r\n";SetDlgItemTextW(h,APPS,(s+selected).c_str());}return TRUE;}
        break;}
    }return FALSE;
}
}
bool highContrast(){HIGHCONTRASTW hc{sizeof(hc)};return SystemParametersInfoW(SPI_GETHIGHCONTRAST,sizeof(hc),&hc,0)&&(hc.dwFlags&HCF_HIGHCONTRASTON);}
void resetAsync(){scopeDirty.store(true);if(auto h=worker.load())PostMessageW(h,Reconcile,1,0);}
void publish(bool force){
    auto fg=GetForegroundWindow();static HWND prev=nullptr;
    DWORD pid=0;GetWindowThreadProcessId(fg,&pid);static DWORD lastPID=DWORD(-1);
    if(!force&&fg==prev&&pid==lastPID)return;
    scopeDirty.store(true);prev=fg;lastPID=pid;int state=Waiting;
    if(!cfg.enabled)state=Off;
    else if(fg&&pid!=GetCurrentProcessId()){
        auto path=pathOf(pid);bool match=cfg.apps.empty();
        for(auto &p:lines(cfg.apps))if(!_wcsicmp(p.c_str(),path.c_str()))match=true;
        if(match){static int own=level(GetCurrentProcessId());int other=level(pid);
            state=other<0||own<0||other>own?Privilege:Ready;lastExternalPrivilege=(state==Privilege);}
    }
    target.store(fg);policy.store(state);configWord.store(cfg.pack());hook_flags(cfg.diagnostics,false);
    resetAsync();
}
int runUI(){
    wchar_t file[32768];DWORD len=GetModuleFileNameW(nullptr,file,32768);if(!len||len==32768)return 2;exe.assign(file,len);
    PWSTR data=nullptr;if(FAILED(SHGetKnownFolderPath(FOLDERID_RoamingAppData,0,nullptr,&data)))return 2;
    fs::path dir=fs::path(data)/L"SOCD Desk";CoTaskMemFree(data);fs::create_directories(dir);ini=(dir/L"settings.ini").wstring();
    if(!readConfig()){cfg=Config{};cfg.enabled=false;broken=true;}
    INITCOMMONCONTROLSEX c{sizeof(c),ICC_HOTKEY_CLASS|ICC_STANDARD_CLASSES};InitCommonControlsEx(&c);
    bg=CreateSolidBrush(RGB(35,35,35));if(!CreateDialogParamW(GetModuleHandleW(nullptr),MAKEINTRESOURCEW(D_MAIN),nullptr,dialog,0))return 2;
    taskbar=RegisterWindowMessageW(L"TaskbarCreated");refresh();bind(cfg.hot);
    focusEvent=SetWinEventHook(EVENT_SYSTEM_FOREGROUND,EVENT_SYSTEM_FOREGROUND,nullptr,event,0,0,WINEVENT_OUTOFCONTEXT);
    desktopEvent=SetWinEventHook(EVENT_SYSTEM_DESKTOPSWITCH,EVENT_SYSTEM_DESKTOPSWITCH,nullptr,event,0,0,WINEVENT_OUTOFCONTEXT);
    publish(true);
    struct Guard {
        std::thread thread{hookThread};
        void stop() {
            if(!thread.joinable())return;
            stopRequested=true;
            if(auto h=worker.load())PostMessageW(h,Stop,0,0);
            thread.join();
        }
        ~Guard(){stop();}
    } guard;
    notifyIcon(NIM_ADD);if(!trayOK||broken||!hotOK)visible();
    if(broken)warn(tr(L"Настройки повреждены. Обработка выключена.",L"Invalid settings. Processing disabled."));
    if(!hotOK)warn(tr(L"Сочетание занято. Выберите другое.",L"Shortcut unavailable. Choose another."));
    SetTimer(ui,1,300,nullptr);MSG m{};while(GetMessageW(&m,nullptr,0,0)>0){
        if(capture>=0 && (m.message==WM_KEYDOWN||m.message==WM_SYSKEYDOWN) && IsWindowVisible(ui)){
            int scan=int((m.lParam>>16)&255);if(!(m.lParam&(1L<<24))&&permittedScan(scan)){
                draft.keys[capture]=BYTE(scan);wchar_t key[80]{};GetKeyNameTextW(LONG(m.lParam),key,80);SetDlgItemTextW(ui,KEY1+capture,key);capture=-1;}
            continue;
        }
        if(!IsDialogMessageW(ui,&m)){TranslateMessage(&m);DispatchMessageW(&m);}
    }
    stopRequested=true;policy=Off;resetAsync();
    if(auto h=worker.load())PostMessageW(h,Stop,0,0);
    guard.stop();notifyIcon(NIM_DELETE);UnregisterHotKey(ui,1);
    if(focusEvent)UnhookWinEvent(focusEvent);if(desktopEvent)UnhookWinEvent(desktopEvent);
    DestroyWindow(ui);DeleteObject(bg);return 0;
}
