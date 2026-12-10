using HaloLite.Linux.Engine;

namespace HaloLite.Linux.Gui;

/// <summary>GUI 进程内的引擎宿主：加载配置、启动引擎、向各页面提供统一入口。</summary>
public static class EngineHost
{
    public static GuiConfig.Data Data { get; } = GuiConfig.Load();
    public static LinuxEngineOptions Options => Data.Options;
    public static LinuxLyricsEngine? Engine { get; private set; }
    public static string? StartError { get; private set; }

    /// <summary>引擎状态变化（含启动完成/失败）时触发，页面据此刷新。</summary>
    public static event EventHandler? Changed;

    public static async Task StartAsync()
    {
        try
        {
            var engine = new LinuxLyricsEngine(Data.Options);
            engine.PushEnabled = Data.PushEnabled;
            Engine = engine;
            await engine.StartAsync().ConfigureAwait(true);
        }
        catch (Exception ex)
        {
            StartError = ex.Message;
        }
        Changed?.Invoke(null, EventArgs.Empty);
    }

    public static void Save() => GuiConfig.Save(Data);

    public static async Task ShutdownAsync()
    {
        if (Engine is not null) await Engine.DisposeAsync();
    }
}
