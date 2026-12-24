# Only the hidden test window's close handler writes the marker.
$ErrorActionPreference = 'Stop'
$dir = Join-Path (Split-Path $PSScriptRoot) '.tmp'
New-Item -ItemType Directory -Path $dir -Force | Out-Null
$exe = Join-Path $dir 'EvaTestWindow.exe'
$marker = Join-Path $dir 'EvaTestWindow.closed'
if (Test-Path -LiteralPath $marker) { Remove-Item -LiteralPath $marker }
if (!(Test-Path -LiteralPath $exe)) {
    Add-Type -OutputAssembly $exe -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms -TypeDefinition @"
using System;
using System.Windows.Forms;
using System.IO;
class EvaTestWindow : Form {
    [STAThread] static void Main() {
        using (var form = new EvaTestWindow()) {
            form.Text = "HolmBar test 564CB226";
            var handle = form.Handle;
            form.FormClosing += (s, e) => {
                File.WriteAllText(Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "EvaTestWindow.closed"), "closed");
                Application.ExitThread();
            };
            var timer = new Timer { Interval = 10000 };
            timer.Tick += (s, e) => Environment.Exit(1);
            timer.Start();
            Application.Run();
        }
    }
}
"@
}
cargo test --quiet live_voice_window -- --ignored
exit $LASTEXITCODE
