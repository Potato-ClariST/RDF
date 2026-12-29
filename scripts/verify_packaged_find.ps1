# Requires PowerShell 7 on Windows. The test runs against a separate disposable
# PDF and a local preferences directory. All input targets the launched window.
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$TestFolder,
    [ValidateSet("Batch","One","Color","SavedColor","Scroll","Open","Interrupt","Restore","Navigate","Resume","Across","Links")][Parameter(Mandatory)][string]$Case,
    [Parameter(Mandatory)][ValidatePattern("^[a-zA-Z0-9-]+$")][string]$RunName,
    [ValidateSet("light","dark")][string]$Theme="light", [switch]$Compact,
    [ValidatePattern("^[a-zA-Z0-9-]+$")][string]$ProfileName
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class RdfWindowCapture {
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h,out uint owner);
    private delegate bool Visit(IntPtr handle, IntPtr unused);
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr parent, Visit visit, IntPtr unused);
    [DllImport("user32.dll")] private static extern int GetDlgCtrlID(IntPtr handle);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] private static extern int GetClassName(IntPtr handle, System.Text.StringBuilder value,int size);
    [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageTimeoutW")] private static extern IntPtr ReadField(IntPtr hwnd,uint msg,int len,System.Text.StringBuilder text,uint flags,int wait,out IntPtr result);
    private static string ReadValue(IntPtr edit) {
        var text = new System.Text.StringBuilder(1024);
        IntPtr result;
        return ReadField(edit,13,text.Capacity,text,2,1000,out result) != IntPtr.Zero ? text.ToString() : "";
    }
    // Validate the actual directory and filename. Never type an absolute
    // path into Save As. Some shell providers silently drop its directory.
    public static bool ConfirmCopy(IntPtr dialog, uint pid, string destination) {
        bool folder=false, name=false;
        IntPtr save=IntPtr.Zero;
        EnumChildWindows(dialog,delegate(IntPtr child, IntPtr unused){
            uint owner;
            if (GetWindowThreadProcessId(child,out owner)==0 || owner!=pid) return true;
            var kind = new System.Text.StringBuilder(128);
            GetClassName(child,kind,kind.Capacity);
            var id=GetDlgCtrlID(child);
            if (id==1 && kind.ToString()=="Button") save=child;
            if (id==1001 && kind.ToString()=="Edit")
                name=ReadValue(child)==System.IO.Path.GetFileName(destination);
            if (kind.ToString()=="ToolbarWindow32")
                folder |= ReadValue(child).EndsWith(System.IO.Path.GetDirectoryName(destination),StringComparison.OrdinalIgnoreCase);
            return true;
        },IntPtr.Zero);
        if (!folder || !name || save==IntPtr.Zero || System.IO.File.Exists(destination)) return false;
        return PostMessageW(save,245,0,IntPtr.Zero);
    }
    public static bool SelectWord(IntPtr handle, int x, int y) {
        for(int k=0; k<2; k++) {
            int xy=(x+k)+(y<<16);
            if (!PostMessageW(handle,512,0,new IntPtr(xy)) ||
                !PostMessageW(handle,513,1,new IntPtr(xy)) ||
                !PostMessageW(handle,514,0,new IntPtr(xy))) return false;
            System.Threading.Thread.Sleep(70);
        }
        return true;
    }
    public static bool PostText(IntPtr hwnd, string text) {
        IntPtr lp = new IntPtr(0x001e0001);
        if (!PostMessageW(hwnd,256,252,lp)) return false;
        foreach(char ch in text) if(!PostMessageW(hwnd,258,(int)ch,lp)) return false;
        return PostMessageW(hwnd,257,252,new IntPtr(0xc01e0001L));
    }
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd, uint msg, int w, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr handle);
    [DllImport("user32.dll")] public static extern uint MapVirtualKeyW(uint vk, uint type);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [StructLayout(LayoutKind.Sequential)] public struct RECT {public int l,t,r,b;}
    [StructLayout(LayoutKind.Sequential)] public struct POINT {public int x,y;}
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h,ref POINT pt);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h,out RECT rect);
    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr mode);
}
"@
function Save-RdfClientFrame([string]$stage) {
    # Keep RDF's rendered cursor outside the page region compared by verify_reading.
    # Send the movement only to our window. Leave drag and hover gestures intact.
    if ($stage -in 'fit','next','back','forward','resumed','autosave','recovered','applied','undo','redo','saved') {
        Send-RdfPointer 475 8 0x200
    }
    Start-Sleep -Milliseconds 210
    Test-RdfTarget
    $prev=[RdfWindowCapture]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
    try {
        $rect=[RdfWindowCapture+RECT]::new()
        if(![RdfWindowCapture]::GetClientRect($window,[ref]$rect)){throw 'Invalid handle'}
        $image=[System.Drawing.Bitmap]::new($rect.r,$rect.b,[System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
        try {
            $g=[System.Drawing.Graphics]::FromImage($image)
            $h=$g.GetHdc()
            try {
                if(![RdfWindowCapture]::PrintWindow($window,$h,3)){throw 'No rendered frame'}
            } finally {
                $g.ReleaseHdc($h)
                $g.Dispose()
            }
            $image.Save((Join-Path $root "$RunName-$stage.png"),[System.Drawing.Imaging.ImageFormat]::Png)
            Write-Output "Captured $stage $($image.Width) x $($image.Height)"
        } finally {
            $image.Dispose()
        }
    } finally {
        $null=[RdfWindowCapture]::SetThreadDpiAwarenessContext($prev)
    }
}

$exe = (Resolve-Path -LiteralPath $Executable).Path
$root = (Resolve-Path -LiteralPath $TestFolder).Path
$base = Join-Path $PSScriptRoot '../tests/fixtures/schedule.pdf'
if ($Case -in 'Across','Links') { $base = Join-Path $root 'Reading.pdf' }
if (!$ProfileName) { $ProfileName = $RunName }
$settings = Join-Path $root "settings-$ProfileName"
$null = [System.IO.Directory]::CreateDirectory($settings)
$doc = if ($Case -eq 'Restore') { Join-Path $root "$ProfileName-recovered.pdf" } else { Join-Path $root "$RunName.pdf" }
$original = Join-Path $root "$ProfileName.pdf"
if ($Case -notin 'Restore','Resume') {
    [System.IO.File]::Copy($base,$doc,$false)
} elseif (![IO.File]::Exists($original) -or (Get-FileHash -LiteralPath $base).Hash -ne (Get-FileHash -LiteralPath $original).Hash) {
    throw 'Expected an unchanged test fixture from the previous launch'
}
$dir = Split-Path $exe -Parent
if (!(Test-Path (Join-Path $dir 'pdfium.dll'))) { throw 'Missing portable runtime' }
$before = (Get-FileHash -LiteralPath $base).Hash
$start = [System.Diagnostics.ProcessStartInfo]::new($exe)
$start.WorkingDirectory = $dir
$start.UseShellExecute = $false
$null = $start.Environment.Remove("RDF_PDFIUM_DIR")
$start.Environment["RDF_SETTINGS_DIR"] = $settings
$start.ArgumentList.Add('--theme')
$start.ArgumentList.Add($Theme)
if ($Compact) { $start.ArgumentList.Add('--compact') }
if ($Case -notin 'Scroll','Navigate','Resume','Restore','Links') { $start.ArgumentList.Add('--edit') }
if ($Case -notin 'Restore','Resume') { $start.ArgumentList.Add($doc) }
$proc = [System.Diagnostics.Process]::Start($start)
try {
    # A transient startup window can precede the real RDF viewport.
    $limit = [DateTime]::UtcNow.AddSeconds(20)
    $candidate = [IntPtr]::Zero
    do {
        Start-Sleep -Milliseconds 150
        $proc.Refresh()
        if ($proc.HasExited) { throw 'RDF exited during startup' }
        if ($proc.MainWindowTitle -eq 'RDF' -and $proc.MainWindowHandle) {
            if ($candidate -eq $proc.MainWindowHandle) { break }
            $candidate = $proc.MainWindowHandle
        } else {
            $candidate = [IntPtr]::Zero
        }
    } while ([DateTime]::UtcNow -lt $limit)
    if (!$candidate -or $candidate -ne $proc.MainWindowHandle) { throw 'RDF did not open its window' }
    # AccessKit initializes after the native window has a first frame.
    Start-Sleep -Milliseconds 500
    $proc.Refresh()
    function Wait-RdfElement ([string]$Name) {
        $deadline = [DateTime]::UtcNow.AddSeconds(12)
        do {
            Start-Sleep -Milliseconds 120
            if ($proc.HasExited) { throw "Process exited before $Name" }
            $proc.Refresh()
            $win = [System.Windows.Automation.AutomationElement]::FromHandle($window)
            $all = $win.FindAll(
                [System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition
            )
            foreach ($item in $all) {
                if ($item.Current.Name -like $Name -and $item.Current.IsEnabled) { return $item }
            }
        } while ([DateTime]::UtcNow -lt $deadline)
        Save-RdfClientFrame 'control-timeout'
        throw "Could not find the RDF control '$Name' in $RunName"
    }
    function Invoke-RdfControl ([string]$Name) {
        $item = Wait-RdfElement $Name
        Write-Output "RDF $RunName - $Name"
        $action = $null
        if ($item.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$action)) {
            $action.Invoke()
        } elseif ($item.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$action)) {
            $action.Select()
        } elseif ($item.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$action)) {
            $action.Toggle()
        } else { throw "Cannot activate $Name" }
        Start-Sleep -Milliseconds 240
    }
    function Test-RdfTarget {
        $proc.Refresh()
        [uint32]$owner=0
        if ($proc.HasExited -or !$window -or $window -ne $proc.MainWindowHandle -or
            ![RdfWindowCapture]::GetWindowThreadProcessId($window,[ref]$owner) -or $owner -ne $proc.Id) {
            throw "Lost isolated RDF window, exited $($proc.HasExited), expected $window, actual $($proc.MainWindowHandle), owner $owner, app $($proc.Id)"
        }
    }
    function Send-RdfKey([int]$vk) {
        Test-RdfTarget
        $scan=[RdfWindowCapture]::MapVirtualKeyW([uint32]$vk,0)
        $lp=1+($scan -shl 16)
        if ($vk -in 35,36,37,38,39,40,45){$lp=$lp+(1 -shl 24)}
        if (![RdfWindowCapture]::PostMessageW($window,256,$vk,$lp)){throw 'Test key down failed'}
        Start-Sleep -Milliseconds 65
        Test-RdfTarget
        if (![RdfWindowCapture]::PostMessageW($window,257,$vk,([long]$lp+3221225472))){throw 'Test key up failed'}
        Start-Sleep -Milliseconds 230
    }
    function Send-RdfText([string]$Text) {
        foreach ($letter in $Text.ToCharArray()) {
            Test-RdfTarget
            if (![RdfWindowCapture]::PostText($window,[string]$letter)){throw 'Test character failed'}
            Start-Sleep -Milliseconds 100
        }
        Start-Sleep -Milliseconds 300
    }
    function Invoke-RdfHistory {
        $null=Wait-RdfElement '復原'
        Save-RdfClientFrame 'applied'
        Invoke-RdfControl '復原'
        $null=Wait-RdfElement '重做'
        Save-RdfClientFrame 'undo'
        Invoke-RdfControl '重做'
        $null=Wait-RdfElement '復原'
        Save-RdfClientFrame 'redo'
    }
    function Assert-RdfMiddlePage {
        # Only the middle page of this three-page fixture has both actions enabled.
        $null = Wait-RdfElement '上一頁'
        $null = Wait-RdfElement '下一頁'
    }
    function Send-RdfPointer([int]$x, [int]$y, [int]$message, [bool]$held = $false) {
        Test-RdfTarget
        $scale = [RdfWindowCapture]::GetDpiForWindow($window) / 96
        $pos = ([int]($x * $scale)) -bor (([int]($y * $scale)) -shl 16)
        if (![RdfWindowCapture]::PostMessageW($window,$message,[int]$held,$pos)) {
            throw 'Cannot send pointer input to the test window'
        }
        Start-Sleep -Milliseconds 85
    }
    function Get-RdfSheetBottom([string]$stage) {
        $file=Join-Path $root "$RunName-$stage.png"
        $frame=[Drawing.Bitmap]::FromFile($file)
        try {
            $scale = [RdfWindowCapture]::GetDpiForWindow($window)/96
            $height = [int]($frame.Height/$scale)
            $width = [int]($frame.Width/$scale)
            if ($Case -eq 'Across' -and ($height -ne 850 -or $width -ne 1280)) {
                throw 'Use standard window size for the cross-page drag'
            }
            # Probe inside the white margin to avoid letters, colours and the pointer.
            $center = $width/2 + 75
            if ($Case -eq 'Across') { $center -= 110 }
            $probe = [int](($center + 0.34*($height-253))*$scale)
            for ($edge=212; $edge -lt $height-52; $edge++) {
                if ($frame.GetPixel($probe,[int]($edge*$scale)).R -lt 252) {return $edge}
            }
            throw 'Missing paper edge'
        } finally {
            $frame.Dispose()
        }
    }
    function Invoke-RdfLink([int]$y) {
        # Wait for the PDF text and link layer. The page bitmap can appear first.
        if ($y -eq 389) {
            $ready=$false
            $scale=[RdfWindowCapture]::GetDpiForWindow($window)/96
            $until=[datetime]::UtcNow.AddSeconds(6)
            do {
                Send-RdfPointer 617 $y 0x200
                Send-RdfPointer 618 $y 0x200
                Save-RdfClientFrame 'hover'
                $frame=[Drawing.Bitmap]::FromFile((Join-Path $root "$RunName-hover.png"))
                try {
                    # The hover underline extends into the white margin after the text.
                    for ($row=$y; $row -lt $y+20; $row++) {
                        $pixel=$frame.GetPixel([int](810*$scale),[int]($row*$scale))
                        if ($pixel.B -gt $pixel.R + 90) { $ready=$true; break }
                    }
                } finally { $frame.Dispose() }
            } while (!$ready -and [datetime]::UtcNow -lt $until)
            if (!$ready) { throw 'Page link did not respond to hover' }
        }
        Send-RdfPointer 618 $y 0x200
        Send-RdfPointer 618 $y 0x201 $true
        Send-RdfPointer 618 $y 0x202
        Start-Sleep -Milliseconds 350
    }
    function Send-RdfScroll([switch]$Boundary) {
        $oldDpi = [RdfWindowCapture]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
        try {
            $rect = [RdfWindowCapture+RECT]::new()
            if (![RdfWindowCapture]::GetClientRect($window,[ref]$rect)) { throw 'Invalid client area' }
            $origin = [RdfWindowCapture+POINT]::new()
            if (![RdfWindowCapture]::ClientToScreen($window,[ref]$origin)) { throw 'Cannot map the client area' }
            $height = $rect.b * 96 / [RdfWindowCapture]::GetDpiForWindow($window)
        } finally {
            $null = [RdfWindowCapture]::SetThreadDpiAwarenessContext($oldDpi)
        }
        # Measure a short wheel movement in the actual window. The same
        # event can move a different distance on different Windows hosts.
        $initial = Get-RdfSheetBottom 'first'
        $target = $height - 233
        $steps = 3
        $transition = 0
        $y = [int]($rect.b * 0.55)
        for ($i = 1; $i -le $steps; $i++) {
            Test-RdfTarget
            $x = [int]($rect.r * 0.55) + $i
            $client = $x -bor ($y -shl 16)
            $screen = (($origin.x + $x) -band 65535) -bor (($origin.y + $y) -shl 16)
            if (![RdfWindowCapture]::PostMessageW($window,0x0200,0,$client) -or
                ![RdfWindowCapture]::PostMessageW($window,0x020A,(-120 -shl 16),$screen)) {
                throw 'Could not send the wheel event to the test window'
            }
            Start-Sleep -Milliseconds 105
            if ($i -eq 3) {
                Start-Sleep -Milliseconds 380
                Save-RdfClientFrame 'probe'
                $delta = ($initial - (Get-RdfSheetBottom 'probe'))/3
                if ($delta -lt 3 -or $delta -gt 52) {throw "Unexpected wheel increment $delta"}
                $steps = [int][Math]::Round($target / $delta)
                $transition = [Math]::Max(3,[int][Math]::Round($steps * 0.45))
            }
            if ($i -eq $transition) {
                Start-Sleep -Milliseconds 380
                Save-RdfClientFrame 'transition'
                if ($Boundary) { return }
            }
        }
        Start-Sleep -Milliseconds 650
        Save-RdfClientFrame 'wheel'
        Assert-RdfMiddlePage
    }
    function Save-RdfRecoveredCopy {
        # Address only the Save As dialog owned by our isolated child.
        if ([IO.File]::Exists($doc)) { throw 'Refusing to overwrite test output' }
        Test-RdfTarget
        Invoke-RdfControl '儲存'
        $desktop=[System.Windows.Automation.AutomationElement]::RootElement
        $condition=[System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty,$proc.Id),
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty,'#32770'))
        $limit=[datetime]::UtcNow.AddSeconds(10)
        do {
            Start-Sleep -Milliseconds 180
            $dialog=$desktop.FindFirst([System.Windows.Automation.TreeScope]::Children,$condition)
        } while (!$dialog -and [datetime]::UtcNow -lt $limit)
        if (!$dialog) {throw 'RDF did not ask for a separate output'}
        $handle=[IntPtr]::new($dialog.Current.NativeWindowHandle)
        do {
            Start-Sleep -Milliseconds 250
            $accepted=[RdfWindowCapture]::ConfirmCopy($handle,$proc.Id,$doc)
        } while (!$accepted -and [datetime]::UtcNow -lt $limit)
        if (!$accepted) {throw 'Could not verify the exact test directory and recovered name'}
        $limit=[datetime]::UtcNow.AddSeconds(15)
        while (![IO.File]::Exists($doc) -and [datetime]::UtcNow -lt $limit) {
            Start-Sleep -Milliseconds 180
        }
        $null=Wait-RdfElement '已儲存*'
        if (![IO.File]::Exists($doc)) {throw 'Missing separate recovered PDF'}
        Save-RdfClientFrame 'saved'
    }
    function Get-RdfDrafts {
        $rootDir=Join-Path $settings 'recovery'
        if (Test-Path -LiteralPath $rootDir) {
            Get-ChildItem -Directory -LiteralPath $rootDir -Filter 'draft-*' | ForEach-Object {
                $copy=Join-Path $_.FullName 'draft.pdf'
                if ([IO.File]::Exists($copy)) { Get-Item -LiteralPath $copy }
            }
        }
    }
    $window=$proc.MainWindowHandle
    Test-RdfTarget
    if ($Case -in 'Restore','Resume') {
        if ($Case -eq 'Restore') {
            $null=Wait-RdfElement '復原副本'
            Save-RdfClientFrame 'offer'
            Invoke-RdfControl '稍後處理'
            Save-RdfClientFrame 'later'
            Invoke-RdfControl '復原文件*'
            Invoke-RdfControl '復原副本'
            $null=Wait-RdfElement '*復原 · *.pdf'
            Save-RdfClientFrame 'recovered'
            Save-RdfRecoveredCopy
            if (@(Get-RdfDrafts).Count) {throw 'Recovery copy survived a successful save'}
        } else {
            $null=Wait-RdfElement '查看全部'
            Save-RdfClientFrame 'home'
            Invoke-RdfControl "$ProfileName.pdf"
            Assert-RdfMiddlePage
            Save-RdfClientFrame 'resumed'
        }
    } elseif ($Case -in 'Scroll','Navigate','Links') {
        $null=Wait-RdfElement '下一頁'
    } else {
        $null = Wait-RdfElement '內容'
    }
    Save-RdfClientFrame 'first'
    if ($Case -in 'One', 'Batch') {
        Invoke-RdfControl '搜尋'
        Send-RdfText 'Monday'
        Send-RdfKey 13
        $null = Wait-RdfElement '*7 筆*'
        Send-RdfKey 114
        Save-RdfClientFrame 'second'
        Invoke-RdfControl '取代文字*Ctrl+H'
        Send-RdfText 'Friday'
        if ($Case -eq 'Batch') { Invoke-RdfControl '全部' }
        Invoke-RdfControl '預覽取代'
        $null=Wait-RdfElement '套用取代'
        Save-RdfClientFrame 'preview'
        Invoke-RdfControl '套用取代'
        Invoke-RdfHistory
    } elseif ($Case -in 'Color', 'SavedColor', 'Interrupt') {
        Invoke-RdfControl '螢光筆'
        if ($Case -in 'Color','Interrupt') { Invoke-RdfControl '綠色' }
        Save-RdfClientFrame 'palette'
        Test-RdfTarget
        $scale = [RdfWindowCapture]::GetDpiForWindow($window)/96
        if ($Compact) {throw 'The word-selection test uses the standard window size'}
        $oldDpi = [RdfWindowCapture]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
        try {
            $client = [RdfWindowCapture+RECT]::new()
            if (![RdfWindowCapture]::GetClientRect($window,[ref]$client) -or
                [Math]::Abs($client.r - 1280 * $scale) -gt 1 -or
                [Math]::Abs($client.b - 850 * $scale) -gt 1) {
                throw 'The word-selection test requires room for 1280 x 850 logical points'
            }
        } finally {
            $null = [RdfWindowCapture]::SetThreadDpiAwarenessContext($oldDpi)
        }
        # Select the first Monday on the schedule in reading mode. This
        # sends no global keystrokes or clicks and leaves the cursor alone.
        Invoke-RdfControl '閱讀'
        Start-Sleep -Milliseconds 310
        Test-RdfTarget
        if (![RdfWindowCapture]::SelectWord($window,[int](554*$scale),[int](425*$scale))) {throw 'Select failed'}
        Save-RdfClientFrame 'selection'
        $null = Wait-RdfElement '複製所選文字'
        Invoke-RdfControl '編輯'
        Invoke-RdfControl '螢光筆'
        Invoke-RdfHistory
    } elseif ($Case -eq 'Links') {
        Invoke-RdfLink 389
        Save-RdfClientFrame 'jump'
        $null=Wait-RdfElement '上一頁'
        Invoke-RdfControl '返回'
        Invoke-RdfLink 421
        Save-RdfClientFrame 'section'
        Assert-RdfMiddlePage
        Invoke-RdfControl '返回'
        Invoke-RdfLink 455
        Save-RdfClientFrame 'confirm'
        $null=Wait-RdfElement '在瀏覽器開啟'
        Invoke-RdfControl '取消'
        Invoke-RdfLink 490
        Save-RdfClientFrame 'unsupported'
        $null=Wait-RdfElement '未開啟連結*'
    } elseif ($Case -eq 'Across') {
        Invoke-RdfControl '螢光筆'
        Invoke-RdfControl '綠色'
        Send-RdfScroll -Boundary
        $edge=Get-RdfSheetBottom 'transition'
        if ($edge -le 300 -or $edge -ge 635) {throw 'Expected two sheets and a visible page break'}
        Send-RdfPointer 431 ($edge-71) 0x200
        Send-RdfPointer 431 ($edge-71) 0x201 $true
        Send-RdfPointer 540 ($edge-70) 0x200 $true
        Send-RdfPointer 590 ($edge+25) 0x200 $true
        Send-RdfPointer 698 ($edge+113) 0x200 $true
        Save-RdfClientFrame 'drag'
        Send-RdfPointer 698 ($edge+113) 0x202
        Invoke-RdfHistory
    } elseif ($Case -eq 'Scroll') {
        Send-RdfScroll
        Invoke-RdfControl '上一頁'
        Send-RdfKey 34
        Start-Sleep -Milliseconds 650
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'second'
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '單頁'
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'single'
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '連續捲動'
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'continuous'
    }
    if ($Case -eq 'Interrupt') {
        $null=Wait-RdfElement '已暫存*'
        $copies=@(Get-RdfDrafts)
        if ($copies.Count -ne 1 -or !$copies[0].Length) { throw 'Expected a single recovery PDF' }
        if ((Get-FileHash -LiteralPath $doc).Hash -ne $before) {throw 'Autosave changed the source'}
        Save-RdfClientFrame 'autosave'
        # Exercise startup in a concurrent window while the draft is in use.
        $start.ArgumentList.Clear()
        $start.ArgumentList.Add('--capture')
        $out=Join-Path $root "$RunName-live.png"
        $start.ArgumentList.Add($out)
        $observer=[System.Diagnostics.Process]::Start($start)
        try {
            if (!$observer.WaitForExit(18000) -or $observer.ExitCode -ne 0 -or ![IO.File]::Exists($out)) {
                throw 'Cannot check live-session exclusion'
            }
        } finally { $observer.Dispose() }
        Test-RdfTarget
        if ($proc.MainModule.FileName -ne $exe) {
            throw 'Lost the launched test executable'
        }
        # Simulate an unexpected exit of precisely this disposable child process.
        $proc.Kill()
        if (!$proc.WaitForExit(5000)) { throw 'Test process has not exited' }
        if ((Get-FileHash -LiteralPath $doc).Hash -ne $before) { throw 'Unexpected original change' }
        Write-Output 'Recovery copy survived termination. Source unchanged.'
        return
    }
    if ($Case -eq 'Navigate') {
        Invoke-RdfControl '頁寬'
        Save-RdfClientFrame 'fit'
        Invoke-RdfControl '下一頁'
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'next'
        Invoke-RdfControl '返回'
        Save-RdfClientFrame 'back'
        Invoke-RdfControl '前進'
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'forward'
        Invoke-RdfControl '檔案'
        Invoke-RdfControl '最近檔案'
        Save-RdfClientFrame 'recent'
        Invoke-RdfControl '關閉'
    }
    if ($Case -in 'One','Batch','Color','SavedColor','Across'){
        Invoke-RdfControl '儲存'
        Write-Output (Wait-RdfElement '已儲存*').Current.Name
        if ((Get-FileHash -LiteralPath $doc).Hash -eq $before){throw 'Did not save the synthetic copy'}
        Save-RdfClientFrame 'saved'
        if (@(Get-RdfDrafts).Count) {throw 'Draft survived save'}
    } elseif ($Case -notin 'Restore','Resume') {
        if ((Get-FileHash -LiteralPath $doc).Hash -ne $before){throw 'Read or cancel changed synthetic copy'}
    } else {
        if ((Get-FileHash -LiteralPath $original).Hash -ne $before){throw 'Original was overwritten'}
    }
    $null=$proc.CloseMainWindow()
    if (!$proc.WaitForExit(10000) -or $proc.ExitCode -ne 0) { throw "Could not close the test window" }
    if ($Case -in 'Color','SavedColor') {
        $saved = Get-Content -LiteralPath (Join-Path $settings 'rdf-settings.ron') -Raw
        if ($saved -notmatch '"rdf\.tool-colors\.v1"\s*:\s*"#46DE81 ') {throw 'Expected the green highlighter after restart'}
    }
} finally {
    if ($Case -eq 'Restore' -and !$proc.HasExited -and $proc.MainModule.FileName -eq $exe -and
        @(Get-RdfDrafts).Count -and (Get-FileHash -LiteralPath $original).Hash -eq $before) {
        # A failed dialog check must leave the recovery copy intact for a retry.
        $proc.Kill()
        $null = $proc.WaitForExit(5000)
    }
    if (!$proc.HasExited) {
        $null = $proc.CloseMainWindow()
        if (!$proc.WaitForExit(1500)) {
            Write-Warning "The test window for $doc has unsaved changes and remains open."
        }
    }
    $proc.Dispose()
}
