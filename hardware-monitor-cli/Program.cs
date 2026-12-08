using System.Text.Json;
using System.Text.Json.Serialization;
using LibreHardwareMonitor.Hardware;
using System.Net;
using System.Text;
using System.Runtime.InteropServices;

// Запуск: либо как Windows Service, либо как консольное приложение
var builder = Host.CreateDefaultBuilder(args)
    .UseWindowsService(options => { options.ServiceName = "HardwareMonitorCli"; })
    .ConfigureServices(services => { services.AddHostedService<HardwareMonitorService>(); });

await builder.Build().RunAsync();

// ─── Hosted Service ────────────────────────────────────────────────────────────

public class HardwareMonitorService : BackgroundService
{
    private readonly Computer _computer;
    private HttpListener? _listener;

    public HardwareMonitorService()
    {
        _computer = new Computer
        {
            IsCpuEnabled = true,
            IsGpuEnabled = true,
            IsMemoryEnabled = true,
            IsStorageEnabled = true,
            IsMotherboardEnabled = true
        };
    }

    private volatile bool _computerReady;

    protected override async Task ExecuteAsync(CancellationToken stoppingToken)
    {
        // Open the port first so the app sees the sidecar right away; opening the
        // hardware (driver, SMBus, storage) can take several seconds.
        _listener = new HttpListener();
        _listener.Prefixes.Add("http://localhost:8765/");

        try
        {
            _listener.Start();
            Console.Error.WriteLine("LibreHardwareMonitor service started on http://localhost:8765");
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Failed to start HTTP server: {ex.Message}");
            return;
        }

        _ = Task.Run(() =>
        {
            _computer.Open();
            _computerReady = true;
            Console.Error.WriteLine(
                $"Hardware opened. Elevated: {Environment.IsPrivilegedProcess}, PawnIO installed: {LibreHardwareMonitor.PawnIo.PawnIo.IsInstalled}");
        }, stoppingToken);

        while (!stoppingToken.IsCancellationRequested)
        {
            try
            {
                var context = await _listener.GetContextAsync().WaitAsync(stoppingToken);
                _ = Task.Run(() => HandleRequest(context, stoppingToken), stoppingToken);
            }
            catch (OperationCanceledException)
            {
                break;
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine($"Error accepting request: {ex.Message}");
            }
        }
    }

    private async Task HandleRequest(HttpListenerContext context, CancellationToken stoppingToken)
    {
        var request = context.Request;
        var response = context.Response;

        try
        {
            if (!_computerReady)
            {
                response.StatusCode = 503;
                response.OutputStream.Close();
                return;
            }

            var metrics = CollectMetrics();
            var json = JsonSerializer.Serialize(metrics);
            var buffer = Encoding.UTF8.GetBytes(json);

            response.ContentType = "application/json";
            response.ContentLength64 = buffer.Length;
            response.StatusCode = 200;
            await response.OutputStream.WriteAsync(buffer, 0, buffer.Length, stoppingToken);
            response.OutputStream.Close();
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine($"Error handling request: {ex.Message}");
            try
            {
                response.OutputStream.Close();
            }
            catch
            {
            }
        }
    }

    private SystemMetrics CollectMetrics()
    {
        float? cpuTemp = null;
        float? gpuTemp = null;
        float? gpuUsage = null;
        float cpuUsageTotal = 0;

        foreach (var hardware in _computer.Hardware)
        {
            hardware.Update();

            foreach (var sensor in hardware.Sensors)
            {
                if (!sensor.Value.HasValue) continue;

                var value = sensor.Value.Value;
                var sensorName = sensor.Name?.ToLower() ?? "";

                switch (sensor.SensorType)
                {
                    case SensorType.Temperature:
                        if (value < -30 || value > 200) continue;
                        switch (hardware.HardwareType)
                        {
                            case HardwareType.Cpu:
                                if (sensorName.Contains("package") || sensorName.Contains("total"))
                                    cpuTemp = value;
                                else if (!cpuTemp.HasValue)
                                    cpuTemp = value;
                                break;
                            case HardwareType.GpuAmd:
                            case HardwareType.GpuNvidia:
                            case HardwareType.GpuIntel:
                                if (sensorName.Contains("core") && !sensorName.Contains("memory"))
                                    gpuTemp = value;
                                else if (!gpuTemp.HasValue && !sensorName.Contains("memory") &&
                                         !sensorName.Contains("junction"))
                                    gpuTemp = value;
                                break;
                        }

                        break;

                    case SensorType.Load:
                        if (hardware.HardwareType == HardwareType.Cpu)
                        {
                            if (sensorName.Contains("total"))
                                cpuUsageTotal = value;
                        }
                        else if (hardware.HardwareType is HardwareType.GpuNvidia
                                 or HardwareType.GpuAmd
                                 or HardwareType.GpuIntel)
                        {
                            if (sensorName.Contains("core") && !sensorName.Contains("memory")
                                                            && !sensorName.Contains("video"))
                                gpuUsage = value;
                        }

                        break;
                }
            }
        }

        // Fallback: температура CPU с материнской платы
        if (!cpuTemp.HasValue)
        {
            foreach (var hardware in _computer.Hardware)
            {
                if (hardware.HardwareType != HardwareType.Motherboard) continue;
                hardware.Update();
                foreach (var sensor in hardware.Sensors)
                {
                    if (sensor.SensorType != SensorType.Temperature || !sensor.Value.HasValue) continue;
                    var value = sensor.Value.Value;
                    var name = sensor.Name?.ToLower() ?? "";
                    if (value >= -30 && value <= 200 &&
                        (name.Contains("cpu") || name.Contains("package") ||
                         name.Contains("tctl") || name.Contains("tdie") || name.Contains("processor")))
                    {
                        cpuTemp = value;
                        break;
                    }
                }

                if (cpuTemp.HasValue) break;
            }
        }

        var disks = new List<DiskUsage>();
        foreach (var drive in DriveInfo.GetDrives())
        {
            try
            {
                if (!drive.IsReady || drive.DriveType != DriveType.Fixed) continue;
                var total = (ulong)drive.TotalSize;
                var available = (ulong)drive.AvailableFreeSpace;
                var used = total - available;
                disks.Add(new DiskUsage
                {
                    Name = drive.Name,
                    MountPoint = drive.RootDirectory.FullName,
                    TotalSpace = total,
                    AvailableSpace = available,
                    UsedSpace = used,
                    UsagePercent = total > 0 ? (float)used / total * 100 : 0
                });
            }
            catch
            {
            }
        }

        var (memTotal, memUsed) = MemoryHelper.GetMemoryInfo();
        var extra = CollectExtraSensors();

        return new SystemMetrics
        {
            CpuUsage = cpuUsageTotal,
            CpuTemperature = cpuTemp,
            GpuUsage = gpuUsage,
            GpuTemperature = gpuTemp,
            MemoryTotal = memTotal,
            MemoryUsed = memUsed,
            Disks = disks,
            CpuPower = extra.CpuPower,
            CpuClock = extra.CpuClock,
            GpuPower = extra.GpuPower,
            GpuClock = extra.GpuClock,
            VramUsed = extra.VramUsed,
            VramTotal = extra.VramTotal,
            FanCpu = extra.FanCpu,
            FanGpu = extra.FanGpu,
            FanCase = extra.FanCase,
            FanPump = extra.FanPump,
            // Explains a missing CPU temperature to the UI: the driver (PawnIO) needs a
            // privileged process and must be installed system-wide.
            CpuTemperatureIssue = cpuTemp.HasValue ? null
                : !Environment.IsPrivilegedProcess ? "not_elevated"
                : !LibreHardwareMonitor.PawnIo.PawnIo.IsInstalled ? "no_driver"
                : null
        };
    }

    /// <summary>
    /// Power, clocks, VRAM and fans for the live values. Reads sensors that
    /// CollectMetrics has just updated; motherboard fans are on its sub-hardware
    /// (the Super I/O chip), which is updated here.
    /// </summary>
    private ExtraSensors CollectExtraSensors()
    {
        var result = new ExtraSensors();
        static string Name(ISensor s) => s.Name?.ToLower() ?? "";
        static bool Valid(ISensor s) => s.Value.HasValue && !float.IsNaN(s.Value.Value);

        // CPU: package power, average of the per-core clocks.
        var cpu = _computer.Hardware.FirstOrDefault(h => h.HardwareType == HardwareType.Cpu);
        if (cpu != null)
        {
            var power = cpu.Sensors.Where(s => s.SensorType == SensorType.Power && Valid(s)).ToList();
            result.CpuPower = (power.FirstOrDefault(s => Name(s).Contains("package"))
                               ?? power.FirstOrDefault())?.Value;
            var clocks = cpu.Sensors
                .Where(s => s.SensorType == SensorType.Clock && Valid(s) && s.Value > 0
                            && Name(s).StartsWith("core #") && !Name(s).Contains("effective"))
                .Select(s => s.Value!.Value)
                .ToList();
            if (clocks.Count > 0) result.CpuClock = clocks.Average();
        }

        // GPU: the discrete one when there are several.
        var gpu = _computer.Hardware
            .Where(h => h.HardwareType is HardwareType.GpuNvidia or HardwareType.GpuAmd or HardwareType.GpuIntel)
            .OrderBy(h => h.HardwareType switch
            {
                HardwareType.GpuNvidia => 0,
                HardwareType.GpuAmd => 1,
                _ => 2
            })
            .FirstOrDefault();
        if (gpu != null)
        {
            // The first sensor whose name contains the first name that matches any;
            // with no names, the first sensor of the type.
            ISensor? Find(SensorType type, params string[] names)
            {
                var sensors = gpu.Sensors.Where(s => s.SensorType == type && Valid(s)).ToList();
                if (names.Length == 0) return sensors.FirstOrDefault();
                foreach (var name in names)
                {
                    var hit = sensors.FirstOrDefault(s => Name(s).Contains(name));
                    if (hit != null) return hit;
                }
                return null;
            }

            result.GpuPower = (Find(SensorType.Power, "package", "core", "total")
                               ?? Find(SensorType.Power))?.Value;
            result.GpuClock = Find(SensorType.Clock, "core")?.Value;
            result.VramUsed = Find(SensorType.SmallData, "gpu memory used", "d3d dedicated memory used")?.Value;
            result.VramTotal = Find(SensorType.SmallData, "gpu memory total", "d3d dedicated memory total")?.Value;
            var gpuFans = gpu.Sensors.Where(s => s.SensorType == SensorType.Fan && Valid(s)).ToList();
            if (gpuFans.Count > 0) result.FanGpu = gpuFans.Max(s => s.Value!.Value);
        }

        // Motherboard fans: one named after the CPU, else the first; the rest are
        // case fans, and the fastest of them is shown.
        var boardFans = new List<ISensor>();
        foreach (var board in _computer.Hardware.Where(h => h.HardwareType == HardwareType.Motherboard))
        {
            foreach (var sub in board.SubHardware)
            {
                sub.Update();
                boardFans.AddRange(sub.Sensors.Where(s => s.SensorType == SensorType.Fan && Valid(s)));
            }
        }
        var cpuFan = boardFans.FirstOrDefault(s => Name(s).Contains("cpu")) ?? boardFans.FirstOrDefault();
        result.FanCpu = cpuFan?.Value;
        var caseFans = boardFans.Where(s => s != cpuFan && !Name(s).Contains("pump")).ToList();
        if (caseFans.Count > 0) result.FanCase = caseFans.Max(s => s.Value!.Value);
        // A liquid cooler's pump has its own header (e.g. "Pump Fan #1" on MSI boards),
        // and CPU_FAN is then often empty.
        var pumps = boardFans.Where(s => Name(s).Contains("pump")).ToList();
        if (pumps.Count > 0) result.FanPump = pumps.Max(s => s.Value!.Value);

        return result;
    }

    public override async Task StopAsync(CancellationToken cancellationToken)
    {
        _listener?.Stop();
        _computer.Close();
        Console.Error.WriteLine("LibreHardwareMonitor service stopped.");
        await base.StopAsync(cancellationToken);
    }
}

// ─── Модели ────────────────────────────────────────────────────────────────────

class ExtraSensors
{
    public float? CpuPower, CpuClock, GpuPower, GpuClock, VramUsed, VramTotal, FanCpu, FanGpu, FanCase, FanPump;
}

class DiskUsage
{
    [JsonPropertyName("name")] public string Name { get; set; } = "";
    [JsonPropertyName("mount_point")] public string MountPoint { get; set; } = "";
    [JsonPropertyName("total_space")] public ulong TotalSpace { get; set; }
    [JsonPropertyName("available_space")] public ulong AvailableSpace { get; set; }
    [JsonPropertyName("used_space")] public ulong UsedSpace { get; set; }
    [JsonPropertyName("usage_percent")] public float UsagePercent { get; set; }
}

class SystemMetrics
{
    [JsonPropertyName("cpu_usage")] public float CpuUsage { get; set; }
    [JsonPropertyName("cpu_temperature")] public float? CpuTemperature { get; set; }
    [JsonPropertyName("gpu_usage")] public float? GpuUsage { get; set; }
    [JsonPropertyName("gpu_temperature")] public float? GpuTemperature { get; set; }
    [JsonPropertyName("memory_total")] public ulong MemoryTotal { get; set; }
    [JsonPropertyName("memory_used")] public ulong MemoryUsed { get; set; }
    [JsonPropertyName("disks")] public List<DiskUsage> Disks { get; set; } = new();
    [JsonPropertyName("cpu_temperature_issue")] public string? CpuTemperatureIssue { get; set; }
    [JsonPropertyName("cpu_power")] public float? CpuPower { get; set; }
    [JsonPropertyName("cpu_clock")] public float? CpuClock { get; set; }
    [JsonPropertyName("gpu_power")] public float? GpuPower { get; set; }
    [JsonPropertyName("gpu_clock")] public float? GpuClock { get; set; }
    [JsonPropertyName("vram_used")] public float? VramUsed { get; set; }
    [JsonPropertyName("vram_total")] public float? VramTotal { get; set; }
    [JsonPropertyName("fan_cpu")] public float? FanCpu { get; set; }
    [JsonPropertyName("fan_gpu")] public float? FanGpu { get; set; }
    [JsonPropertyName("fan_case")] public float? FanCase { get; set; }
    [JsonPropertyName("fan_pump")] public float? FanPump { get; set; }
}

[StructLayout(LayoutKind.Sequential)]
struct MEMORYSTATUSEX
{
    public uint dwLength;
    public uint dwMemoryLoad;
    public ulong ullTotalPhys;
    public ulong ullAvailPhys;
    public ulong ullTotalPageFile;
    public ulong ullAvailPageFile;
    public ulong ullTotalVirtual;
    public ulong ullAvailVirtual;
    public ulong ullAvailExtendedVirtual;
}

static class NativeMethods
{
    [DllImport("kernel32.dll", SetLastError = true)]
    [return: MarshalAs(UnmanagedType.Bool)]
    public static extern bool GlobalMemoryStatusEx(ref MEMORYSTATUSEX lpBuffer);
}

static class MemoryHelper
{
    public static (ulong total, ulong used) GetMemoryInfo()
    {
        var memStatus = new MEMORYSTATUSEX { dwLength = (uint)Marshal.SizeOf(typeof(MEMORYSTATUSEX)) };
        if (NativeMethods.GlobalMemoryStatusEx(ref memStatus))
            return (memStatus.ullTotalPhys, memStatus.ullTotalPhys - memStatus.ullAvailPhys);
        return (0, 0);
    }
}