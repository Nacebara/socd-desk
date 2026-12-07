#pragma once
#include <windows.h>
#include <windowsx.h>
#include <commctrl.h>
#include <wtsapi32.h>
#include <shellapi.h>
#include <dwmapi.h>
#include <uxtheme.h>
#include <avrt.h>
#include <atomic>
#include <array>
#include <vector>
#include <string>
#include <algorithm>
#include <cstdint>
#include <cstddef>
#include <cwctype>
#include <sstream>
#include <fstream>
#include <filesystem>
#include <thread>
#include <memory>
#include <utility>
static_assert(sizeof(void*)==8);
enum : UINT { Reconcile=WM_APP+10, Stop, Tray, Focus, Recreate, Pick, BenchCtl };
constexpr ULONG_PTR Own=0x534f434444455331ull, Fixture=0x534f434454455354ull;
enum Reason { Off, Waiting, Ready, Privilege, Multiple, Desktop, ReleaseKeys, Error };
struct Config {
    BYTE keys[4]={30,32,17,31}; BYTE modes[2]={1,1};
    WORD hot=MAKEWORD(VK_F9,HOTKEYF_CONTROL|HOTKEYF_ALT);
    bool enabled=true, english=false, beep=false, diagnostics=false;
    std::wstring apps;
    uint64_t pack() const {
        uint64_t n=0; for(int i=0;i<4;i++) n|=uint64_t(keys[i])<<(8*i);
        return n|(uint64_t(modes[0])<<32)|(uint64_t(modes[1])<<34);
    }
};
extern "C" bool core_reset(uint8_t,bool),core_retry();
extern "C" void core_config(uint64_t),core_clear_bit(uint32_t);
extern "C" uint8_t core_physical(),core_barrier();
extern "C" int core_edge(uint32_t,bool);
extern "C" uint32_t deliver(const int16_t*,uint32_t);
extern std::atomic<HWND> worker, target;
extern std::atomic<int> reason, policy;
extern std::atomic<uint64_t> configWord, resets, reinstalls;
extern std::atomic<bool> testing, scopeDirty;
extern std::atomic<int> benchMode;
extern std::atomic<int64_t> benchHook;
extern std::atomic<bool> stopRequested, priorityOK;
extern HWND ui;
uint64_t sampleCursor();
std::vector<int64_t> sampleSince(uint64_t);

int64_t tick();
std::wstring pathOf(DWORD pid);
int level(DWORD pid);
bool inputDesktop();
void hookThread();
void publish(bool force);
void resetAsync();
std::wstring timing();
int selftest(const std::wstring& file,int variant);
int runUI();
bool highContrast();

extern "C" void hook_flags(bool diagnostics, bool fixture);
