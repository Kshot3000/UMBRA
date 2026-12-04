using System.Diagnostics;
using System.Drawing;
using System.Net;
using System.Net.Http.Json;
using System.Text.Json;
using System.Windows.Forms;
using Microsoft.Web.WebView2.WinForms;
using Microsoft.Web.WebView2.Core;

namespace UmbraDesktop;

static class Program
{
    [STAThread]
    static void Main(string[] args)
    {
        ApplicationConfiguration.Initialize();
        try { Application.Run(new ConsoleWindow(args)); }
        catch (Exception error) { MessageBox.Show(error.Message,"UMBRA startup failed",MessageBoxButtons.OK,MessageBoxIcon.Error); }
    }
}

sealed class ConsoleWindow : Form
{
    readonly WebView2 view = new() { Dock = DockStyle.Fill, DefaultBackgroundColor = Color.FromArgb(8,8,13) };
    readonly HttpClient http = new() { Timeout = TimeSpan.FromSeconds(5) };
    readonly string mode, distro, repo;
    readonly int port;
    readonly Label loading = new() { Dock=DockStyle.Fill, ForeColor=Color.FromArgb(208,188,255), TextAlign=ContentAlignment.MiddleCenter, Font=new Font("Segoe UI",15), Text="UMBRA  ·  Starting operator console..." };
    Process? backend;
    string? token;
    bool closing;
    string BaseUrl => $"http://127.0.0.1:{port}/";

    public ConsoleWindow(string[] args)
    {
        string Option(string key,string fallback) { int i=Array.IndexOf(args,key);return i>=0&&i+1<args.Length?args[i+1]:fallback; }
        mode=Option("--mode","native").ToLowerInvariant();
        distro=Option("--distro","octanode");
        repo=Option("--repo","");
        if(mode!="native"&&mode!="wsl")throw new ArgumentException("Select native or wsl mode.");
        if(string.IsNullOrWhiteSpace(repo))throw new ArgumentException("Pass --repo with an UMBRA checkout.");
        port=int.Parse(Option("--port","8765"));
        if(port<1024||port>65535)throw new ArgumentException("Invalid port.");
        Text="UMBRA — Compute in the dark | Windows Console";
        Size=new Size(1440,960); MinimumSize=new Size(760,560); StartPosition=FormStartPosition.CenterScreen; BackColor=Color.FromArgb(8,8,13);
        Controls.Add(loading); Shown+=async (_,_)=>await StartAsync();
        FormClosing+=OnClosing;
    }

    async Task StartAsync()
    {
        try
        {
            // Never attach to an unknown listener. This process owns its backend.
            try { using var existing=await http.GetAsync(BaseUrl+"api/session"); throw new InvalidOperationException("Console port already occupied. Choose a different --port."); }
            catch(HttpRequestException) { }
            catch(TaskCanceledException) { throw new InvalidOperationException("Port did not respond; choose another port."); }
            var psi=new ProcessStartInfo(mode=="wsl"?"wsl.exe":"py.exe"){UseShellExecute=false,CreateNoWindow=true,RedirectStandardOutput=true,RedirectStandardError=true};
            if(mode=="wsl")
            {
                foreach(string a in new[]{"-d",distro,"--","python3",repo.TrimEnd('/')+"/apps/umbra-console/server.py","--repo",repo,"--port",port.ToString(),"--no-browser"})psi.ArgumentList.Add(a);
            }
            else
            {
                foreach(string a in new[]{"-3",Path.Combine(repo,"apps","umbra-console","server.py"),"--repo",repo,"--port",port.ToString(),"--no-browser"})psi.ArgumentList.Add(a);
            }
            backend=Process.Start(psi)??throw new InvalidOperationException("Cannot launch local service.");
            backend.OutputDataReceived+=(_,e)=>Debug.WriteLine(e.Data);
            backend.ErrorDataReceived+=(_,e)=>Debug.WriteLine(e.Data);
            backend.BeginOutputReadLine();backend.BeginErrorReadLine();
            for(int i=0;i<60;i++)
            {
                if(backend.HasExited)throw new InvalidOperationException("Local service exited. Check Python, repo path and WSL distro.");
                try
                {
                    using var json=await http.GetFromJsonAsync<JsonDocument>(BaseUrl+"api/session");
                    token=json?.RootElement.GetProperty("token").GetString();
                    if(!string.IsNullOrWhiteSpace(token))break;
                }
                catch(HttpRequestException){ }
                catch(TaskCanceledException){ }
                await Task.Delay(250);
            }
            if(string.IsNullOrWhiteSpace(token))throw new InvalidOperationException("Local service not reachable. Check WSL localhost forwarding and the selected port.");
            var env=await CoreWebView2Environment.CreateAsync(userDataFolder:Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"UMBRA","WebView2"));
            await view.EnsureCoreWebView2Async(env);
            var core=view.CoreWebView2;
            core.Settings.AreDevToolsEnabled=false;
            core.Settings.AreDefaultContextMenusEnabled=false;
            core.Settings.IsStatusBarEnabled=false;
            bool IsLocal(string url)=>Uri.TryCreate(url,UriKind.Absolute,out var u)&&u.Scheme=="http"&&u.Host=="127.0.0.1"&&u.Port==port;
            void External(string url){if(Uri.TryCreate(url,UriKind.Absolute,out var u)&&u.Scheme=="https")Process.Start(new ProcessStartInfo(url){UseShellExecute=true});}
            core.NavigationStarting+=(_,e)=>{if(!IsLocal(e.Uri)){e.Cancel=true;External(e.Uri);}};
            core.NewWindowRequested+=(_,e)=>{e.Handled=true;External(e.Uri);};
            core.PermissionRequested+=(_,e)=>e.State=CoreWebView2PermissionState.Deny;
            Controls.Remove(loading);Controls.Add(view);view.Source=new Uri(BaseUrl);
        }
        catch(Exception error){loading.Text="UMBRA could not start.\n\n"+error.Message+"\n\nCheck the README and close this window."; }
    }
    async Task Post(string route)
    {
        using var request=new HttpRequestMessage(HttpMethod.Post,BaseUrl+route){Content=JsonContent.Create(new{})};
        request.Headers.Add("Origin",BaseUrl.TrimEnd('/'));request.Headers.Add("X-UMBRA-Token",token);
        using var response=await http.SendAsync(request);response.EnsureSuccessStatusCode();
    }
    async void OnClosing(object? sender,FormClosingEventArgs e)
    {
        if(closing)return;
        e.Cancel=true;
        if(token!=null)
        {
            try
            {
                using var status=await http.GetFromJsonAsync<JsonDocument>(BaseUrl+"api/status");
                if(status!=null&&status.RootElement.GetProperty("current").ValueKind==JsonValueKind.Object&&status.RootElement.GetProperty("current").GetProperty("state").GetString()=="running")
                {
                    if(MessageBox.Show("A local UMBRA job is running. Stop the job and close?","UMBRA",MessageBoxButtons.YesNo,MessageBoxIcon.Warning)!=DialogResult.Yes)return;
                    await Post("api/stop");
                    for(int i=0;i<40;i++){await Task.Delay(250);using var s=await http.GetFromJsonAsync<JsonDocument>(BaseUrl+"api/status");if(s?.RootElement.GetProperty("current").GetProperty("state").GetString()!="running")break;}
                }
                await Post("api/shutdown");
            }
            catch(Exception ex){MessageBox.Show("Could not stop the local service safely: "+ex.Message+"\nUse a terminal to inspect the service. The console will stay open.","UMBRA",MessageBoxButtons.OK,MessageBoxIcon.Warning);return;}
        }
        else if(backend is {HasExited:false})backend.Kill(entireProcessTree:true);
        closing=true;Close();
    }
}
