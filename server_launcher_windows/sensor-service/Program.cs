using System.Diagnostics;
using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;
using System.ServiceProcess;
using System.Text.Json;
using LibreHardwareMonitor.Hardware;
using Microsoft.Win32;

if (args is ["--install-pawnio"])
{
    using var driver = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\PawnIO");
    if (driver is not null)
        return 0;

    using var setup = Process.Start(new ProcessStartInfo(
        Path.Combine(AppContext.BaseDirectory, "PawnIO_setup.exe"), "-install -silent")
    {
        UseShellExecute = false,
        WorkingDirectory = AppContext.BaseDirectory
    }) ?? throw new InvalidOperationException("Could not start PawnIO setup.");
    setup.WaitForExit();
    // Windows Installer treats a nonzero EXE custom action result as a failure.
    if (setup.ExitCode == 3010)
        Console.WriteLine("PawnIO installed. Restart Windows to finish driver setup.");
    return setup.ExitCode is 0 or 183 or 3010 ? 0 : setup.ExitCode;
}

using var service = new SensorService();
ServiceBase.Run(service);
return 0;

sealed class SensorService : ServiceBase
{
    private readonly CancellationTokenSource stop = new();
    private Task? worker;
    private byte[] latest = "{}\n"u8.ToArray();

    public SensorService()
    {
        ServiceName = "ServerLauncherSensors";
        CanStop = true;
    }

    protected override void OnStart(string[] args)
    {
        var server = CreatePipe();
        worker = Task.WhenAll(Task.Run(() => Collect(stop.Token)),
            Task.Run(() => Serve(server, stop.Token)));
    }

    protected override void OnStop()
    {
        stop.Cancel();
        try { worker?.Wait(TimeSpan.FromSeconds(5)); }
        catch (AggregateException error) when (error.InnerExceptions.All(e => e is OperationCanceledException)) { }
    }

    private static NamedPipeServerStream CreatePipe()
    {
        var security = new PipeSecurity();
        security.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.NetworkSid, null),
            PipeAccessRights.FullControl, AccessControlType.Deny));
        security.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.LocalSystemSid, null),
            PipeAccessRights.FullControl, AccessControlType.Allow));
        security.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.AuthenticatedUserSid, null),
            PipeAccessRights.Read | PipeAccessRights.Synchronize, AccessControlType.Allow));
        return NamedPipeServerStreamAcl.Create("ServerLauncher.SensorTelemetry.v1", PipeDirection.Out, 1,
            PipeTransmissionMode.Byte, PipeOptions.Asynchronous, 0, 65536, security);
    }

    private async Task Serve(NamedPipeServerStream pipe, CancellationToken token)
    {
        using (pipe)
        {
            while (!token.IsCancellationRequested)
            {
                await pipe.WaitForConnectionAsync(token);
                try
                {
                    using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
                    deadline.CancelAfter(TimeSpan.FromSeconds(1));
                    await pipe.WriteAsync(Volatile.Read(ref latest), deadline.Token);
                    // DisconnectNamedPipe discards unread buffers. Give the client time to read
                    // the framed snapshot without letting a non-reading client block the service.
                    await Task.Delay(TimeSpan.FromMilliseconds(300), token);
                }
                catch (IOException) { } // A reader can disconnect mid-snapshot.
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
                finally { pipe.Disconnect(); }
            }
        }
    }

    private async Task Collect(CancellationToken token)
    {
        var computer = new Computer
        {
            IsCpuEnabled = true,
            IsGpuEnabled = true,
            IsMemoryEnabled = true,
            IsMotherboardEnabled = true,
            IsStorageEnabled = true
        };
        computer.Open();
        try
        {
            using var timer = new PeriodicTimer(TimeSpan.FromSeconds(3));
            do
            {
                var hardware = new List<object>();
                var sensors = new List<Reading>();
                foreach (var device in computer.Hardware)
                    CollectDevice(device, hardware, sensors);
                var payload = JsonSerializer.SerializeToUtf8Bytes(new
                {
                    sensor_hardware = hardware,
                    hardware_sensors = sensors,
                    temp = sensors.Where(x => x.SensorType == "Temperature")
                });
                Volatile.Write(ref latest, payload.Length < 1024 * 1024
                    ? [.. payload, (byte)'\n']
                    : "{}\n"u8.ToArray());
            }
            while (await timer.WaitForNextTickAsync(token));
        }
        finally { computer.Close(); }
    }

    private static void CollectDevice(IHardware device, List<object> hardware, List<Reading> sensors)
    {
        device.Update();
        var id = device.Identifier.ToString();
        hardware.Add(new { device.Name, Identifier = id, HardwareType = device.HardwareType.ToString() });
        foreach (var sensor in device.Sensors)
        {
            if (sensor.SensorType is (SensorType.Temperature or SensorType.Power or SensorType.Clock
                or SensorType.Voltage or SensorType.Fan or SensorType.Load or SensorType.SmallData)
                && !sensor.Name.Contains("Distance to TjMax", StringComparison.OrdinalIgnoreCase)
                && sensor.Value is float value && float.IsFinite(value))
                sensors.Add(new(sensor.Name, sensor.Identifier.ToString(), id, sensor.SensorType.ToString(), value));
        }
        foreach (var child in device.SubHardware)
            CollectDevice(child, hardware, sensors);
    }

    private sealed record Reading(string Name, string Identifier, string Parent, string SensorType, float Value);
}
