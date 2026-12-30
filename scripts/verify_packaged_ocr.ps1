param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$TestFolder,
    [ValidateSet("English", "TraditionalChinese", "Mixed", "Orders", "Skew")][string]$Language = "English",
    [switch]$Screenshots
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
if ($Screenshots) { . "$PSScriptRoot/verify_window.ps1" }
$exe = (Resolve-Path -LiteralPath $Executable).Path
$root = (Resolve-Path -LiteralPath $TestFolder).Path
$doc = Join-Path $root "$Language-saved.pdf"
# The supplied scan stays untouched even when this script is run on its own.
[System.IO.File]::Copy((Join-Path $root "$Language.pdf"), $doc, $false)
$dir = Split-Path $exe -Parent
if (!(Test-Path (Join-Path $dir 'pdfium.dll'))) { throw 'Missing portable runtime' }
$before = (Get-FileHash -LiteralPath $doc).Hash
$start = [System.Diagnostics.ProcessStartInfo]::new($exe)
$start.WorkingDirectory = $dir
$start.UseShellExecute = $false
$null = $start.Environment.Remove("RDF_PDFIUM_DIR")
# Keep test paths, history and recovery copies in this temporary workspace.
$settings = Join-Path $root "settings-$Language"
$start.Environment["RDF_SETTINGS_DIR"] = [IO.Directory]::CreateDirectory($settings).FullName
$start.ArgumentList.Add('--theme')
$start.ArgumentList.Add($(if ($Language -eq 'English') { 'light' } else { 'dark' }))
$start.ArgumentList.Add($doc)
$proc = [System.Diagnostics.Process]::Start($start)
try {
    $limit = [DateTime]::UtcNow.AddSeconds(20)
    do {
        Start-Sleep -Milliseconds 100
        $proc.Refresh()
    } while (!$proc.HasExited -and !$proc.MainWindowHandle -and [DateTime]::UtcNow -lt $limit)
    if ($proc.HasExited -or !$proc.MainWindowHandle) { throw 'RDF did not open its window' }
    # AccessKit initializes after the native window has a first frame.
    Start-Sleep -Milliseconds 500
    $proc.Refresh()
    $window = $proc.MainWindowHandle
    function Save-RdfOcrFrame([string]$Stage) {
        if (!$Screenshots) { return }
        Start-Sleep -Milliseconds 380
        Save-RdfWindowFrame $proc $window (Join-Path $root "$Language-$Stage.png")
    }
    function Wait-RdfElement ([string]$Name) {
        $deadline = [DateTime]::UtcNow.AddSeconds(16)
        do {
            Start-Sleep -Milliseconds 120
            if ($proc.HasExited) { throw "Process exited before $Name" }
            $proc.Refresh()
            $win = [System.Windows.Automation.AutomationElement]::FromHandle($proc.MainWindowHandle)
            $all = $win.FindAll(
                [System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition
            )
            foreach ($item in $all) {
                if ($item.Current.Name -like $Name -and $item.Current.IsEnabled) { return $item }
            }
        } while ([DateTime]::UtcNow -lt $deadline)
        $available = ($all | ForEach-Object { $_.Current.Name }) -join ' | '
        throw "Could not find $Name. Visible controls: $available"
    }
    function Invoke-RdfControl ([string]$Name) {
        $item = Wait-RdfElement $Name
        Write-Output "RDF $Language - $Name"
        $action = $null
        if ($item.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$action)) {
            $action.Invoke()
        } elseif ($item.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$action)) {
            $action.Select()
        } else { throw "Cannot activate $Name" }
    }
    # Repeated capability queries and recognition must share a live
    # Windows Runtime apartment on the PDF worker.
    Invoke-RdfControl '辨識本頁文字 (OCR)'
    $null = Wait-RdfElement '開始辨識'
    Save-RdfOcrFrame 'choose'
    Invoke-RdfControl '取消'
    Invoke-RdfControl '辨識本頁文字 (OCR)'
    if ($Language -eq 'TraditionalChinese') { Invoke-RdfControl '繁體中文' } else { Invoke-RdfControl '英文' }
    Save-RdfOcrFrame 'language'
    Invoke-RdfControl '開始辨識'
    Write-Output (Wait-RdfElement '已辨識 1 頁*').Current.Name
    Save-RdfOcrFrame 'recognized'
    if ($Language -in @('Mixed', 'Orders', 'Skew')) {
        # Undo must restore the scan prompt. Redo must make the page searchable
        # again. Once the second scan is selected, run the other engine over
        # the entire document. Skip the first scan, plus any digital or blank pages.
        Invoke-RdfControl '編輯'
        Invoke-RdfControl '復原'
        $null = Wait-RdfElement '辨識本頁文字 (OCR)'
        Save-RdfOcrFrame 'undo'
        Invoke-RdfControl '重做'
        $null = Wait-RdfElement '復原'
        Save-RdfOcrFrame 'redo'
        Invoke-RdfControl '下一頁'
        Invoke-RdfControl '辨識本頁文字 (OCR)'
        Invoke-RdfControl '繁體中文'
        Invoke-RdfControl '全部'
        Save-RdfOcrFrame 'all'
        Invoke-RdfControl '開始辨識'
        $skip = if ($Language -eq 'Mixed') { 3 } else { 1 }
        Write-Output (Wait-RdfElement "已辨識 1 頁，略過 $skip 頁*").Current.Name
        Save-RdfOcrFrame 'processed'
    }
    Invoke-RdfControl '儲存'
    Write-Output (Wait-RdfElement '已儲存*').Current.Name
    Save-RdfOcrFrame 'saved'
    if ((Get-FileHash -LiteralPath $doc).Hash -eq $before) { throw "Scan was not saved" }
    $null = $proc.CloseMainWindow()
    if (!$proc.WaitForExit(10000) -or $proc.ExitCode -ne 0) { throw "Could not close the test window" }
} finally {
    if (!$proc.HasExited) {
        $null = $proc.CloseMainWindow()
        $null = $proc.WaitForExit(1500)
    }
    $proc.Dispose()
}
