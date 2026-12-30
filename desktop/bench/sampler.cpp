// Separate Windows sampler. Only descendants of the supplied test PID enter the data.
#define _WIN32_WINNT 0x0A00
#define _UNICODE
#include <windows.h>
#include <tlhelp32.h>
#include <psapi.h>
#include <pdh.h>
#include <pdhmsg.h>
#include <cstdio>
#include <cstdlib>
#include <cmath>
#include <cstdint>
#include <string>
#include <vector>
#include <map>
#include <set>
#include <algorithm>
using u64=unsigned long long;
static u64 ticks(FILETIME x){return ((u64)x.dwHighDateTime<<32)+x.dwLowDateTime;}
static u64 epoch(){FILETIME f;GetSystemTimePreciseAsFileTime(&f);return (ticks(f)-116444736000000000ULL)/10000;}
static long long qpc(){LARGE_INTEGER t;QueryPerformanceCounter(&t);return t.QuadPart;}
static FILE *errors;
static void check(bool valid,const char *op,DWORD rc){if(!valid){fprintf(errors,"%s: %lu\n",op,rc);fflush(errors);exit(5);}}
struct PM2 {PROCESS_MEMORY_COUNTERS_EX base; SIZE_T PrivateWorkingSetSize; ULONG64 SharedCommitUsage;};
static_assert(sizeof(PM2)==96);
struct Usage {u64 cpu=0,ws=0,privateWS=0,commit=0,cycles=0;DWORD error=0;};
static Usage get(DWORD id){
    Usage u; HANDLE p=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,FALSE,id);
    if(!p){u.error=GetLastError();return u;}
    FILETIME created,exitAt,kernel,user;
    PM2 m={}; m.base.cb=sizeof m;
    if(!GetProcessTimes(p,&created,&exitAt,&kernel,&user)) u.error=GetLastError();
    else u.cpu=ticks(kernel)+ticks(user);
    if(!GetProcessMemoryInfo(p,(PROCESS_MEMORY_COUNTERS*)&m,sizeof m)) u.error=GetLastError();
    u.ws=m.base.WorkingSetSize;u.commit=m.base.PrivateUsage;u.privateWS=m.PrivateWorkingSetSize;
    QueryProcessCycleTime(p,&u.cycles);
    CloseHandle(p);return u;
}
static std::set<DWORD> tree(DWORD root){
    HANDLE s=CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0);
    check(s!=INVALID_HANDLE_VALUE,"process snapshot",GetLastError());
    PROCESSENTRY32W e={};e.dwSize=sizeof e;
    std::vector<std::pair<DWORD,DWORD>> pairs;
    if(Process32FirstW(s,&e))do{pairs.emplace_back(e.th32ProcessID,e.th32ParentProcessID);}while(Process32NextW(s,&e));
    CloseHandle(s);
    std::set<DWORD> ids{root};size_t last;
    do{
        last=ids.size();
        for(auto pair:pairs)if(ids.count(pair.second))ids.insert(pair.first);
    }while(last!=ids.size());
    return ids;
}
struct Query{
    PDH_HQUERY query=nullptr;
    PDH_HCOUNTER busy=nullptr,shared=nullptr,dedicated=nullptr,committed=nullptr,procid=nullptr,privateWS=nullptr;
    void add(PDH_HCOUNTER& c,const wchar_t* name){
        auto status=PdhAddEnglishCounterW(query,name,0,&c);
        check(!status,"register counter",status);
    }
    Query(){
        auto status=PdhOpenQueryW(nullptr,0,&query);check(!status,"open query",status);
        add(busy,L"\\GPU Engine(*)\\Utilization Percentage");
        add(shared,L"\\GPU Process Memory(*)\\Shared Usage");
        add(dedicated,L"\\GPU Process Memory(*)\\Dedicated Usage");
        add(committed,L"\\GPU Process Memory(*)\\Total Committed");
        add(procid,L"\\Process V2(*)\\Process ID");
        add(privateWS,L"\\Process V2(*)\\Working Set - Private");
    }
    ~Query(){PdhCloseQuery(query);}
    template <class Fn> void each(PDH_HCOUNTER c,Fn fn){
        const DWORD format=PDH_FMT_DOUBLE|PDH_FMT_NOCAP100;
        DWORD bytes=0,count=0;
        auto rc=PdhGetFormattedCounterArrayW(c,format,&bytes,&count,nullptr);
        if((DWORD)rc!=PDH_MORE_DATA){fprintf(errors,"size %lx at %llu\n",(unsigned long)rc,epoch());return;}
        std::vector<unsigned char> data(bytes+8192);
        bytes=static_cast<DWORD>(data.size());
        auto arr=reinterpret_cast<PDH_FMT_COUNTERVALUE_ITEM_W*>(data.data());
        rc=PdhGetFormattedCounterArrayW(c,format,&bytes,&count,arr);
        if(rc){fprintf(errors,"array %lx at %llu\n",(unsigned long)rc,epoch());return;}
        for(DWORD i=0;i<count;i++){
            const auto &v=arr[i].FmtValue;
            if(v.CStatus<=1&&std::isfinite(v.doubleValue))fn(std::wstring(arr[i].szName),v.doubleValue);
        }
    }
};
static std::string ascii(const std::wstring &name){
    std::string out;
    for(wchar_t c:name)out.push_back(c>0&&c<128&&c!=','?char(c):'?');
    return out;
}
static DWORD gpu_pid(const std::wstring &s){
    if(s.size()<5 || _wcsnicmp(s.c_str(),L"pid_",4)!=0)return 0;
    return wcstoul(s.c_str()+4,nullptr,10);
}
struct WindowCheck{DWORD root;bool found=false;bool blue=false;};
static BOOL CALLBACK check_window(HWND h,LPARAM data){
    auto &check=*reinterpret_cast<WindowCheck*>(data);
    DWORD pid=0;GetWindowThreadProcessId(h,&pid);
    if(pid!=check.root||!IsWindowVisible(h)||IsIconic(h))return TRUE;
    RECT r={};if(!GetClientRect(h,&r)||r.right!=340||r.bottom!=372)return TRUE;
    POINT center={170,186};
    if(!ClientToScreen(h,&center))return TRUE;
    check.found=true;
    // Test only the expected turquoise player pixel. Do not retain desktop content.
    HDC screen=GetDC(nullptr);COLORREF c=GetPixel(screen,center.x,center.y);ReleaseDC(nullptr,screen);
    check.blue=c!=CLR_INVALID&&GetRValue(c)<100&&GetGValue(c)>130&&GetBValue(c)>176;
    return FALSE;
}
int wmain(int argc,wchar_t **argv){
    if(argc!=3)return 1;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    DWORD root=wcstoul(argv[1],nullptr,10);
    if(!root || !SetCurrentDirectoryW(argv[2]))return 2;
    errors=fopen("sampler-log.txt","w");if(!errors)return 3;
    auto metrics=fopen("processes.csv","w"), gpu=fopen("gpu.csv","w"), sys=fopen("system.csv","w");
    check(metrics&&gpu&&sys,"open result",GetLastError());
    HANDLE process=OpenProcess(SYNCHRONIZE|PROCESS_QUERY_LIMITED_INFORMATION,FALSE,root);
    check(process!=nullptr,"open root",GetLastError());
    LARGE_INTEGER freq; QueryPerformanceFrequency(&freq);
    SYSTEM_INFO si;GetNativeSystemInfo(&si);
    fprintf(metrics,"seq,pid,cpu100ns,ws,privateWS,privateCommit,pdhPrivateWS,cycles,error\n");
    fprintf(gpu,"seq,pid,metric,instance,value\n");
    fprintf(sys,"seq,wallMs,qpc,freq,cpus,pidCount,engineCounters,systemIdle,kernel,user,freeRam,sampleMs\n");
    Query query;
    auto start=qpc();
    WindowCheck wc{root};
    int probes=0;
    for(int seq=0;seq<240;seq++){
        long long deadline=start+seq*freq.QuadPart;
        auto remaining=(deadline-qpc())*1000/freq.QuadPart;
        if(WaitForSingleObject(process,(DWORD)std::max<long long>(0,remaining))!=WAIT_TIMEOUT)break;
        auto began=qpc();
        auto ids=tree(root);
        auto rc=PdhCollectQueryData(query.query);
        check(!rc,"collect counters",rc);
        auto now=qpc();auto wall=epoch();
        FILETIME idle,kernel,user;GetSystemTimes(&idle,&kernel,&user);
        MEMORYSTATUSEX mem={};mem.dwLength=sizeof mem;GlobalMemoryStatusEx(&mem);
        std::map<DWORD,Usage> usage;
        for(auto id:ids)usage[id]=get(id);
        std::map<std::wstring,DWORD> pid;
        query.each(query.procid,[&](const std::wstring &s,double n){if(ids.count((DWORD)n))pid[s]=(DWORD)n;});
        std::map<DWORD,u64> privateWS;
        query.each(query.privateWS,[&](const std::wstring &s,double v){if(pid.count(s))privateWS[pid[s]]=(u64)v;});
        for(auto &pair:usage){
            auto id=pair.first;auto &u=pair.second;
            fprintf(metrics,"%d,%lu,%llu,%llu,%llu,%llu,%llu,%llu,%lu\n",seq,id,u.cpu,u.ws,u.privateWS,u.commit,privateWS[id],u.cycles,u.error);
        }
        int engines=0;
        auto record=[&](PDH_HCOUNTER h,const char *metric){
            query.each(h,[&](const std::wstring &s,double v){
                DWORD id=gpu_pid(s);
                if(h==query.busy&&id)engines++;
                if(!ids.count(id))return;
                fprintf(gpu,"%d,%lu,%s,%s,%.10f\n",seq,id,metric,ascii(s).c_str(),v);
            });
        };
        if(seq>0)record(query.busy,"busy");
        record(query.dedicated,"dedicated");record(query.shared,"shared");record(query.committed,"committed");
        auto cost=(qpc()-began)*1000.0/freq.QuadPart;
        fprintf(sys,"%d,%llu,%lld,%lld,%lu,%zu,%d,%llu,%llu,%llu,%llu,%.4f\n",seq,wall,now,freq.QuadPart,si.dwNumberOfProcessors,ids.size(),engines,ticks(idle),ticks(kernel),ticks(user),mem.ullAvailPhys,cost);
        fflush(sys);fflush(metrics);fflush(gpu);fflush(errors);
        if(!wc.blue&&probes<4){
            wc.found=false;
            EnumWindows(check_window,reinterpret_cast<LPARAM>(&wc));
            if(wc.found)++probes;
        }
    }
    DWORD code=0;GetExitCodeProcess(process,&code);
    CloseHandle(process);
    fprintf(errors,"playerPixel=%s checks=%d\n",wc.blue?"visible":"unconfirmed",probes);
    fprintf(errors,"root=%lu exit=%lu\n",root,code);
    fclose(sys);fclose(metrics);fclose(gpu);fclose(errors);
    return code?6:0;
}
