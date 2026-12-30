# Requires PowerShell 7 on Windows. The test runs against a separate disposable
# PDF and a local preferences directory. All input targets the launched window.
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$TestFolder,
    [ValidateSet("Batch","One","Color","SavedColor","Scroll","Open","Interrupt","Restore","Navigate","Resume","Across","Links","Zoom","Review","Conditions","Organizer","Facing","Preview","Marks",'Accessible','Appearance','AppearanceAgain','Speech','Picture','Paragraph','Optimization','Privacy','OfficeWord','OfficeSheet','OfficeSlides','ExportOffice','OptimizationSave','PrivacySave','Compare','Rules','Detect','Guard','GuardCancel','Trust','TrustChanged','Selective')][Parameter(Mandatory)][string]$Case,
    [Parameter(Mandatory)][ValidatePattern("^[a-zA-Z0-9-]+$")][string]$RunName,
    [ValidateSet("light","dark")][string]$Theme="light", [switch]$Compact, [switch]$ReverseSelection,
    [ValidatePattern("^[a-zA-Z0-9-]+$")][string]$ProfileName
)
$ErrorActionPreference = 'Stop'
if ($ReverseSelection -and $Case -ne 'Selective') { throw 'ReverseSelection requires the Selective case' }
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
. "$PSScriptRoot/verify_window.ps1"
function Save-RdfClientFrame([string]$stage) {
    # Keep RDF's rendered cursor outside the page region compared by verify_reading.
    # Send the movement only to our window. Leave drag and hover gestures intact.
    if ($Case -eq 'Zoom' -or $stage -in 'first','single','jump','section','unsupported',
        'fit','next','back','forward','resumed','autosave','recovered','applied','undo','redo','saved') {
        Send-RdfPointer 475 8 0x200
    }
    Start-Sleep -Milliseconds 210
    Test-RdfTarget
    Save-RdfWindowFrame $proc $window (Join-Path $root "$RunName-$stage.png")
}

$exe = (Resolve-Path -LiteralPath $Executable).Path
$root = (Resolve-Path -LiteralPath $TestFolder).Path
$base = Join-Path $PSScriptRoot '../tests/fixtures/schedule.pdf'
if ($Case -in 'Across','Links','Accessible','Appearance','AppearanceAgain','Speech') { $base = Join-Path $root 'Reading.pdf' }
if ($Case -eq 'Rules') { $base = Join-Path $root 'Forms25/External.pdf' }
if ($Case -eq 'Detect') { $base = Join-Path $root 'Forms25/Harbour.pdf' }
if ($Case -eq 'Review') { $base = Join-Path $root 'Comments.pdf' }
if ($Case -in 'Organizer','Facing','Preview') { $base = Join-Path $root 'Strand-A.pdf' }
if ($Case -eq 'Marks') { $base = Join-Path $root 'Mark-paper.pdf' }
if ($Case -eq 'Picture') { $base = Join-Path $root 'Art21/Input-plain-0.pdf' }
if ($Case -eq 'Paragraph') { $base = Join-Path $root 'Typeset21/Harbour.pdf' }
if ($Case -in 'Optimization','OptimizationSave') { $base = Join-Path $root 'Coast22/Harbour.pdf' }
if ($Case -in 'Privacy','PrivacySave') { $base = Join-Path $root 'Inspect22/Privacy-source.pdf' }
$importSamples = @{
    OfficeWord = 'Office23/Import-word.docx'
    OfficeSheet = 'Office23/Import-sheet.xlsx'
    OfficeSlides = 'Office23/Import-slides.pptx'
}
$importing = $importSamples.ContainsKey($Case)
if ($importing) { $base = Join-Path $root $importSamples[$Case] }
if ($Case -eq 'ExportOffice') { $base = Join-Path $root 'Office23/Bay.pdf' }
$protectionFixtures = @{
    Trust = 'Trust26/Timestamped.pdf'
    TrustChanged = 'Trust26/Changed.pdf'
    Selective = 'Select26full/Prior-revision.pdf'
}
$protection = $protectionFixtures.ContainsKey($Case)
if ($protection) {
    if ($Compact -and $Case -eq 'Selective') { throw 'Use standard size for the redaction drag' }
    $base = Join-Path $root $protectionFixtures[$Case]
    if (![IO.File]::Exists($base)) { throw "Missing synthetic PDF $base" }
    # Do not reuse a profile or an existing directory containing screenshots or copies.
    $root = (New-Item -ItemType Directory -Path (Join-Path $root $RunName)).FullName
}
if ($Case -eq 'Compare') {
    $base = Join-Path $root 'Compare/Compare-original.pdf'
    $second = Join-Path $root "$RunName-new.pdf"
    [System.IO.File]::Copy((Join-Path $root 'Compare/Compare-revised.pdf'),$second,$false)
    $secondHash=(Get-FileHash -LiteralPath $second).Hash
}
if ($Case -in 'Guard','GuardCancel') {
    if ($Case -eq 'Guard' -and $env:RDF_VERIFY_GUARD_NATIVE -ne 'temporary-profile-and-test-copies') {
        throw 'Guard requires explicit permission for a temporary AppContainer profile and two new copies'
    }
    $second = Join-Path $root "$RunName-new.pdf"
    [IO.File]::Copy((Join-Path $root 'Reading.pdf'),$second,$false)
    $secondHash=(Get-FileHash -LiteralPath $second).Hash
}
if (!$ProfileName) { $ProfileName = $RunName }
$settings = Join-Path $root "settings-$ProfileName"
$null = [System.IO.Directory]::CreateDirectory($settings)
$doc = if ($Case -eq 'Restore') { Join-Path $root "$ProfileName-recovered.pdf" } else { Join-Path $root "$RunName.pdf" }
if ($importing) { $doc = [IO.Path]::ChangeExtension($doc, [IO.Path]::GetExtension($base)) }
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
if ($Case -in 'Guard','GuardCancel') {
    function Get-RdfGuardSources {
        $sources=@($exe,(Join-Path $dir 'pdfium.dll'),(Join-Path $dir 'rdf-guard.exe'),$second)
        return (@(@($dir,$root)+$sources | ForEach-Object {(Get-Acl -LiteralPath $_).Sddl})+
            @($sources|ForEach-Object {(Get-FileHash -LiteralPath $_).Hash})) -join '|'
    }
    $guardBefore=Get-RdfGuardSources
    $guardTmp=(New-Item -ItemType Directory -Path (Join-Path $settings 'guard-tmp')).FullName
    $start.Environment['TMP']=$guardTmp
    $start.Environment['TEMP']=$guardTmp
    $start.WorkingDirectory=$root
    $null=$start.Environment.Remove('RDF_VERIFY_GUARD_NATIVE')
}
$start.UseShellExecute = $false
$null = $start.Environment.Remove("RDF_PDFIUM_DIR")
$start.Environment["RDF_SETTINGS_DIR"] = $settings
$start.Environment["RDF_SPEECH_TEST"] = "memory"
$start.ArgumentList.Add('--theme')
$start.ArgumentList.Add($Theme)
if ($Compact) { $start.ArgumentList.Add('--compact') }
if (($Compact -and $Case -eq 'Zoom') -or $Case -in 'Picture','Paragraph','Selective') { $start.ArgumentList.Add('--single-page') }
if (!$protection -and $Case -notin 'Scroll','Navigate','Resume','Restore','Links','Zoom','Review','Conditions','Organizer','Facing','Preview','Accessible','Appearance','AppearanceAgain','Speech','Optimization','Privacy','OfficeWord','OfficeSheet','OfficeSlides','ExportOffice','OptimizationSave','PrivacySave','Compare','Rules','Detect','Guard','GuardCancel') { $start.ArgumentList.Add('--edit') }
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
        if ($Case -in 'Compare','Guard','GuardCancel','Selective') {
            # Shell auxiliary windows can briefly take over as MainWindowHandle.
            for ($retry=0; $retry -lt 10 -and !$proc.HasExited -and $window -ne $proc.MainWindowHandle; $retry++) {
                Start-Sleep -Milliseconds 160
                $proc.Refresh()
            }
        }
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
    function Send-RdfSearchField([string]$Name, [string]$Text) {
        # The background test cannot assume that a posted Windows message
        # reached the editor. Read back the value before starting a search or
        # changing a PDF. Match the active editor, including its accessible name.
        $entry = Wait-RdfElement $Name
        $deadline = [DateTime]::UtcNow.AddSeconds(6)
        $pattern = $null
        do {
            Test-RdfTarget
            if ($entry.Current.HasKeyboardFocus -and
                $entry.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
                break
            }
            Start-Sleep -Milliseconds 100
        } while ([DateTime]::UtcNow -lt $deadline)
        if (!$pattern -or $pattern.Current.Value -cne '') {
            throw "Expected a focused, empty $Name"
        }
        # Winit reads WM_CHAR immediately after key-down. A posted test key
        # can reach the window before its text. Confirm each prefix and retry
        # only an unchanged value in the same focused synthetic text field.
        $expected = ''
        foreach ($letter in $Text.ToCharArray()) {
            $next = $expected + $letter
            for ($attempt = 0; $attempt -lt 2; $attempt++) {
                Test-RdfTarget
                if (!$entry.Current.HasKeyboardFocus -or $pattern.Current.Value -cne $expected) {
                    throw "Focus or value changed before posting a character to $Name"
                }
                if (![RdfWindowCapture]::PostText($window, [string]$letter)) { throw "Could not post $Name" }
                $deadline = [DateTime]::UtcNow.AddSeconds(2)
                do {
                    Start-Sleep -Milliseconds 100
                    Test-RdfTarget
                    $actual = $pattern.Current.Value
                    if ($actual -cne $expected) { break }
                } while ([DateTime]::UtcNow -lt $deadline)
                if ($actual -ceq $next) { break }
                if ($actual -cne $expected -or $attempt -eq 1) {
                    Save-RdfClientFrame 'input-error'
                    throw "Expected $next in $Name, received '$actual'"
                }
                Write-Warning "RDF $RunName - synthetic character not received in $Name, retrying once"
            }
            $expected = $next
        }
        Start-Sleep -Milliseconds 230
        if ($pattern.Current.Value -cne $Text) { throw "Incorrect final value in $Name" }
        Write-Output "RDF $RunName - $Name confirmed ($Text)"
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
        Test-RdfTarget
        $scale=[RdfWindowCapture]::GetDpiForWindow($window)/96
        $element=[System.Windows.Automation.AutomationElement]::FromHandle($window)
        $element.SetFocus()
        Start-Sleep -Milliseconds 450
        # Wait for the PDF text and link layer. The page bitmap can appear first.
        if ($y -eq 389) {
            $ready=$false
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
        # Keep move/down/up together. A native mouse-leave can otherwise
        # arrive between them when the real pointer is outside this window.
        Test-RdfTarget
        $pos=([int](618*$scale)) -bor (([int]($y*$scale)) -shl 16)
        if (![RdfWindowCapture]::PostMessageW($window,512,0,($pos-1)) -or
            ![RdfWindowCapture]::PostMessageW($window,512,0,$pos) -or
            ![RdfWindowCapture]::PostMessageW($window,513,1,$pos) -or
            ![RdfWindowCapture]::PostMessageW($window,514,0,$pos)) {
            throw 'Cannot activate link in the test window'
        }
        Start-Sleep -Milliseconds 480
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
    function Open-RdfVerifiedFixture([string]$InputPath) {
        if (![IO.Path]::IsPathFullyQualified($InputPath) -or
            [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($InputPath)) -ne $root -or
            [IO.Path]::GetFileName($InputPath) -ne "$RunName-new.pdf" -or
            ![IO.File]::Exists($InputPath)) { throw 'Expected second fixture in the test directory' }
        Test-RdfTarget
        if ($Case -eq 'Compare') {Invoke-RdfControl '選擇新檔…'} else {Invoke-RdfControl '選擇檔案…'}
        $desktop=[System.Windows.Automation.AutomationElement]::RootElement
        $condition=[System.Windows.Automation.AndCondition]::new(
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ProcessIdProperty,$proc.Id),
            [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::ClassNameProperty,'#32770'))
        # A picker with a parent HWND is a UIA child of the RDF window.
        # Some shell versions expose a separate top-level window instead.
        $appWindow=[System.Windows.Automation.AutomationElement]::FromHandle($window)
        function Find-RdfOpenPicker {
            $candidate=$appWindow.FindFirst([System.Windows.Automation.TreeScope]::Children,$condition)
            if (!$candidate) {
                $candidate=$desktop.FindFirst([System.Windows.Automation.TreeScope]::Children,$condition)
            }
            return $candidate
        }
        $limit=[datetime]::UtcNow.AddSeconds(15)
        do {
            Start-Sleep -Milliseconds 180
            $dialog=Find-RdfOpenPicker
        } while (!$dialog -and [datetime]::UtcNow -lt $limit)
        if (!$dialog) {throw 'RDF did not show the file picker'}
        $handle=[IntPtr]::new($dialog.Current.NativeWindowHandle)
        do {
            Start-Sleep -Milliseconds 250
            $accepted=[RdfWindowCapture]::ConfirmFixture($handle,$proc.Id,$InputPath)
        } while (!$accepted -and [datetime]::UtcNow -lt $limit)
        if (!$accepted) {
            [uint32]$owner=0
            if ([RdfWindowCapture]::GetWindowThreadProcessId($handle,[ref]$owner) -and $owner -eq $proc.Id) {
                $null=[RdfWindowCapture]::PostMessageW($handle,16,0,[IntPtr]::Zero)
            }
            Start-Sleep -Milliseconds 590
            throw 'Could not verify the input directory and exact fixture name'
        }
        if ($Case -eq 'Compare') { $null=Wait-RdfElement '開始比較' }
        $null=Wait-RdfElement ([IO.Path]::GetFileName($InputPath))
        # Windows may still be dismissing the shell dialog after UIA returns.
        # Do not advance until the owned window is again the main window.
        for ($attempt=0; $attempt -lt 16; $attempt++) {
            Start-Sleep -Milliseconds 140
            $proc.Refresh()
            if ($proc.MainWindowHandle -eq $window -and !(Find-RdfOpenPicker)) {
                break
            }
        }
        Test-RdfTarget
    }
    function Save-RdfVerifiedCopy([string]$Control, [string]$Destination, [string]$ExpectedControl) {
        # Use the suggested name only. Never type a destination into an unrelated folder.
        if (![IO.Path]::IsPathFullyQualified($Destination) -or
            [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($Destination)) -ne $root -or
            [IO.File]::Exists($Destination)) { throw 'Expected a new test file directly in TestFolder' }
        Test-RdfTarget
        Invoke-RdfControl $Control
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
            $accepted=[RdfWindowCapture]::ConfirmCopy($handle,$proc.Id,$Destination)
        } while (!$accepted -and [datetime]::UtcNow -lt $limit)
        if (!$accepted) {
            [uint32]$owner=0
            if ([RdfWindowCapture]::GetWindowThreadProcessId($handle,[ref]$owner) -and $owner -eq $proc.Id) {
                $null=[RdfWindowCapture]::PostMessageW($handle,16,0,[IntPtr]::Zero)
            }
            throw 'Could not verify the exact test directory and file name'
        }
        $limit=[datetime]::UtcNow.AddSeconds(20)
        while (![IO.File]::Exists($Destination) -and [datetime]::UtcNow -lt $limit) {
            Start-Sleep -Milliseconds 180
        }
        $null=Wait-RdfElement $ExpectedControl
        if (![IO.File]::Exists($Destination) -or !(Get-Item -LiteralPath $Destination).Length) {
            throw 'Missing or empty copy'
        }
    }
    function Save-RdfRecoveredCopy {
        Save-RdfVerifiedCopy '儲存' $doc '已儲存*'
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
    } elseif ($Case -in 'Trust','TrustChanged') {
        $null=Wait-RdfElement '驗證簽章'
    } elseif ($Case -eq 'Selective') {
        $null=Wait-RdfElement '下一頁'
    } elseif ($Case -in 'Scroll','Navigate','Links','Zoom','Review','Conditions','Organizer','Facing','Preview','Accessible','Appearance','AppearanceAgain','Speech','Optimization','Privacy','OfficeWord','OfficeSheet','OfficeSlides','ExportOffice','OptimizationSave','PrivacySave','Compare','Rules','Detect','Guard','GuardCancel') {
        $null=Wait-RdfElement '下一頁'
    } else {
        $null = Wait-RdfElement '內容'
    }
    Save-RdfClientFrame 'first'
    if ($importing) {
        Invoke-RdfControl '下一頁'
        $null=Wait-RdfElement '上一頁'
        Save-RdfClientFrame 'second'
        Invoke-RdfControl '上一頁'
        $null=Wait-RdfElement '下一頁'
        Save-RdfClientFrame 'back'
        Save-RdfVerifiedCopy '另存 PDF…' (Join-Path $root "$RunName.pdf") '開啟副本'
        Save-RdfClientFrame 'converted'
        Invoke-RdfControl '開啟副本'
        $null=Wait-RdfElement "$RunName.pdf"
        $null=Wait-RdfElement '下一頁'
        Start-Sleep -Milliseconds 440
        Save-RdfClientFrame 'reopened'
        Invoke-RdfControl '下一頁'
        $null=Wait-RdfElement '上一頁'
        Start-Sleep -Milliseconds 430
        Save-RdfClientFrame 'page2'
    } elseif ($Case -in 'Trust','TrustChanged') {
        Invoke-RdfControl '驗證簽章'
        $null=Wait-RdfElement '離線驗證'
        $null=Wait-RdfElement "目前整份文件 · $((Get-Item -LiteralPath $doc).Length) 位元組"
        if ($Case -eq 'TrustChanged') {
            $null=Wait-RdfElement '簽章 1*簽章無效或已簽署的內容被修改'
            $null=Wait-RdfElement '未能驗證，請勿依賴這個簽章。'
            Save-RdfClientFrame 'invalid'
        } else {
            # The synthetic root is intentionally absent from Windows trust.
            $null=Wait-RdfElement '簽章 1*簽署內容完整'
            $null=Wait-RdfElement 'RDF Demo S. Chen'
            $null=Wait-RdfElement '*Windows 不信任根憑證*'
            $null=Wait-RdfElement '*時間戳內容吻合，時間來源未獲信任'
            $null=Wait-RdfElement '目前系統時間'
            Save-RdfClientFrame 'summary'
            Invoke-RdfControl '簽章與憑證鏈詳細資料'
            $null=Wait-RdfElement 'adbe.pkcs7.detached · SHA-256'
            Save-RdfClientFrame 'signer'
            Send-RdfKey 35
            $null=Wait-RdfElement 'RDF Demo Root'
            $null=Wait-RdfElement '指紋 SHA-256'
            Save-RdfClientFrame 'chain'
            Send-RdfKey 36
            Invoke-RdfControl '簽章與憑證鏈詳細資料'
            Invoke-RdfControl '時間戳機構詳細資料'
            $null=Wait-RdfElement 'RDF Demo Timestamp Authority'
            $null=Wait-RdfElement '1.3.6.1.4.1.55555.1'
            Save-RdfClientFrame 'timestamp'
            Send-RdfKey 35
            $null=Wait-RdfElement '憑證 3'
            Save-RdfClientFrame 'authority'
        }
        Invoke-RdfControl '關閉'
        $null=Wait-RdfElement '驗證簽章'
        Save-RdfClientFrame 'closed'
    } elseif ($Case -eq 'Selective') {
        Invoke-RdfControl '工具'
        Invoke-RdfControl '永久遮蔽內容'
        $null=Wait-RdfElement '遮蔽預覽'
        $null=Wait-RdfElement '0 處'
        Save-RdfClientFrame 'preview'
        Test-RdfTarget
        $scale=[RdfWindowCapture]::GetDpiForWindow($window)/96
        $frame=[Drawing.Bitmap]::FromFile((Join-Path $root "$RunName-preview.png"))
        try {
            # This synthetic 440 pt square has blank lower and left margins.
            # Measure the fitted sheet in client pixels before posting a drag.
            if ([math]::Round($frame.Width/$scale) -ne 1280 -or [math]::Round($frame.Height/$scale) -ne 850) {
                throw 'Expected a standard 1280 x 850 test window'
            }
            $left=[int](715*$scale)
            $y=[int](580*$scale)
            while ($left -gt 0 -and $frame.GetPixel($left-1,$y).R -ge 252) { $left-- }
            $x=$left+[int](18*$scale)
            $top=$y
            while ($top -gt 0 -and $frame.GetPixel($x,$top-1).R -ge 252) { $top-- }
            $bottom=$y
            while ($bottom -lt $frame.Height -and $frame.GetPixel($x,$bottom).R -ge 252) { $bottom++ }
            $size=$bottom-$top
            $band=$frame.GetPixel([int](900*$scale),[int](280*$scale))
            if ([math]::Abs($left/$scale-392) -gt 10 -or [math]::Abs($top/$scale-134) -gt 10 -or
                [math]::Abs($size/$scale-646) -gt 10 -or $band.R -gt 50 -or $band.B -lt 90) {
                throw 'Missing the expected fitted sheet or blue header'
            }
        } finally {
            $frame.Dispose()
        }
        # Match the Prior-revision mask in verify_selective.py, rounding outward.
        Test-RdfTarget
        $x0=[math]::Floor($left+.05*$size)-1
        $y0=[math]::Floor($top+.04*$size)-1
        $x1=[math]::Ceiling($left+.95*$size)+1
        $y1=[math]::Ceiling($top+.30*$size)+1
        if ($ReverseSelection) { $x0,$y0,$x1,$y1=$x1,$y1,$x0,$y0 }
        if (![RdfWindowCapture]::DragHeader($window,$proc.Id,$x0,$y0,$x1,$y1,$false)) {
            throw 'Could not drag inside the isolated RDF window'
        }
        $null=Wait-RdfElement '1 處'
        Save-RdfClientFrame 'marked'
        $preview=[Drawing.Bitmap]::FromFile((Join-Path $root "$RunName-marked.png"))
        try {
            foreach ($fx in .06,.94) {
                foreach ($fy in .05,.29) {
                    $pixel=$preview.GetPixel([int]($left+$fx*$size),[int]($top+$fy*$size))
                    if ($pixel.R -gt 5 -or $pixel.G -gt 5 -or $pixel.B -gt 5) {
                        throw "Incomplete redaction at ($fx,$fy). The rectangle must reach the release point"
                    }
                }
            }
        } finally {
            $preview.Dispose()
        }
        # A second drag across the public text loses focus before release.
        # Keep the first mask and do not put an interrupted drag in history.
        Test-RdfTarget
        if (![RdfWindowCapture]::DragHeader($window,$proc.Id,$x0,($top+.34*$size),$x1,($top+.55*$size),$true)) {
            throw 'Could not interrupt the second drag'
        }
        Save-RdfClientFrame 'interrupted'
        $null=Wait-RdfElement '1 處'
        $check=[Drawing.Bitmap]::FromFile((Join-Path $root "$RunName-interrupted.png"))
        try {
            $old=$check.GetPixel([int]($left+.5*$size),[int]($top+.15*$size))
            $new=$check.GetPixel([int]($left+.7*$size),[int]($top+.45*$size))
            if ($old.R -gt 5 -or $new.R -lt 250) { throw 'Interrupted drag changed the existing mark' }
        } finally {
            $check.Dispose()
        }
        Invoke-RdfControl '復原'
        $null=Wait-RdfElement '0 處'
        Save-RdfClientFrame 'undo'
        Invoke-RdfControl '重做'
        $null=Wait-RdfElement '1 處'
        Save-RdfClientFrame 'redo'
        Invoke-RdfControl '匯出遮蔽副本'
        $null=Wait-RdfElement '永久遮蔽 1 處內容？'
        Save-RdfClientFrame 'options'
        Invoke-RdfControl '保留可驗證的文字與圖形'
        Save-RdfClientFrame 'selective'
        $dest=Join-Path $root "$RunName-redacted.pdf"
        Save-RdfVerifiedCopy '另存遮蔽副本' $dest '已建立遮蔽副本'
        $null=Wait-RdfElement '全份 2 頁，*頁保留文字或圖形*'
        $null=Wait-RdfElement '可搜尋文字 * 字，向量圖形 * 個。'
        Save-RdfClientFrame 'exported'
        Invoke-RdfControl '開啟副本'
        $null=Wait-RdfElement "$RunName-redacted.pdf"
        $null=Wait-RdfElement '下一頁'
        Save-RdfClientFrame 'reopened'
        Invoke-RdfControl '下一頁'
        $null=Wait-RdfElement '上一頁'
        Save-RdfClientFrame 'retained'
    } elseif ($Case -in 'Guard','GuardCancel') {
        Invoke-RdfControl '檔案'
        $null=Wait-RdfElement '受限制閱覽…'
        Save-RdfClientFrame 'menu'
        Invoke-RdfControl '受限制閱覽…'
        $null=Wait-RdfElement '選擇檔案…'
        Save-RdfClientFrame 'consent'
        Open-RdfVerifiedFixture $second
        $null=Wait-RdfElement '同意並受限制閱覽'
        Save-RdfClientFrame 'ready'
        if (Get-ChildItem -LiteralPath $guardTmp -Filter 'RDF.View.*') { throw 'Session started before consent' }
        if ($Case -eq 'Guard') {
            $sid=''
            try {
                Invoke-RdfControl '同意並受限制閱覽'
                $null=Wait-RdfElement '下一頁'
                Start-Sleep -Milliseconds 860
                $sessions=@(Get-ChildItem -LiteralPath $guardTmp -Filter 'RDF.View.*' -Directory)
                if ($sessions.Count -ne 1 -or $sessions[0].Name -notmatch '^RDF\.View\.[a-f0-9]{32}$') {
                    throw 'Expected an isolated directory in the dedicated temporary folder'
                }
                $guardDir=$sessions[0].FullName
                $guardProfile=$sessions[0].Name
                $ids=@((Get-Acl -LiteralPath $guardDir).Access.IdentityReference | ForEach-Object {
                    $_.Translate([System.Security.Principal.SecurityIdentifier]).Value
                } | Where-Object {$_ -like 'S-1-15-2-*'} | Select-Object -Unique)
                if ($ids.Count -ne 1) {throw 'Could not identify the temporary profile'}
                $sid=$ids[0]
                $map='HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppContainer'
                $guardEntries=@($guardDir, "$env:LOCALAPPDATA\Packages\$guardProfile", "$map\Mappings\$sid", "$map\Storage\$sid")
                $copies=@(Get-ChildItem -LiteralPath $guardDir -Force)
                if ($copies.Count -ne 2) {throw 'Expected exactly two renderer files'}
                foreach ($pair in @(@('rdf-guard.exe','RDFGuard.exe'),@('pdfium.dll','pdfium.dll'))) {
                    $src=(Get-FileHash -LiteralPath (Join-Path $dir $pair[0])).Hash
                    $dst=(Get-FileHash -LiteralPath (Join-Path $guardDir $pair[1])).Hash
                    if ($src -ne $dst) {throw 'Unexpected renderer copy'}
                }
                $null=Wait-RdfElement '/ 3'
                Save-RdfClientFrame 'page1'
                Invoke-RdfControl '下一頁'
                $null=Wait-RdfElement '上一頁'
                Start-Sleep -Milliseconds 760
                Save-RdfClientFrame 'page2'
                Invoke-RdfControl '縮放比例'
                $null=Wait-RdfElement '150%'
                $null=Wait-RdfElement '400%'
                Save-RdfClientFrame 'presets'
                Invoke-RdfControl '150%'
                Start-Sleep -Milliseconds 740
                $frame=[System.Windows.Automation.AutomationElement]::FromHandle($window)
                $preset=[System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty,'400%')
                if ($frame.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$preset)) {
                    throw 'Zoom menu remained open after the 150% selection'
                }
                Save-RdfClientFrame 'zoom'
                Send-RdfKey 34
                Start-Sleep -Milliseconds 690
                Save-RdfClientFrame 'page3'
                Send-RdfKey 33
                Start-Sleep -Milliseconds 690
                Save-RdfClientFrame 'back'
                $hashes=@('zoom','page3','back' | ForEach-Object {(Get-FileHash -LiteralPath (Join-Path $root "$RunName-$_.png")).Hash})
                if ($hashes[0] -eq $hashes[1] -or $hashes[1] -eq $hashes[2]) {
                    throw 'PageDown or PageUp did not turn the page'
                }
            } finally {
                if (!$proc.HasExited) { Invoke-RdfControl '結束閱覽' }
                $null=Wait-RdfElement '檔案'
                if ($sid) {
                    foreach($retry in 1..12){
                        $remaining=@($guardEntries|Where-Object {Test-Path -LiteralPath $_})
                        if (!$remaining.Count) { break }
                        Start-Sleep -Milliseconds 300
                    }
                    if ($remaining.Count) { throw 'The temporary Windows profile or session files remain' }
                    Write-Output 'Temporary directory, package, SID mapping and storage removed'
                }
            }
        } else {
            Send-RdfKey 27
            $null=Wait-RdfElement '檔案'
        }
        if (Get-ChildItem -LiteralPath $guardTmp -Filter 'RDF.View.*') {throw 'Temporary directory remains'}
        if ((Get-FileHash -LiteralPath $second).Hash -ne $secondHash) {throw 'Isolated input changed'}
        if ((Get-RdfGuardSources) -ne $guardBefore) {throw 'Original files, folders or permissions changed'}
        $null=Wait-RdfElement "$RunName.pdf"
        Save-RdfClientFrame 'restored'
    } elseif ($Case -eq 'Compare') {
        Invoke-RdfControl '檔案'
        Save-RdfClientFrame 'menu'
        Invoke-RdfControl '比較文件*'
        $null=Wait-RdfElement '選擇新檔…'
        Save-RdfClientFrame 'choose'
        Open-RdfVerifiedFixture $second
        Save-RdfClientFrame 'ready'
        Invoke-RdfControl '交換兩檔'
        Save-RdfClientFrame 'swapped'
        Invoke-RdfControl '交換兩檔'
        Invoke-RdfControl '開始比較'
        $null=Wait-RdfElement '另存報告*'
        Save-RdfClientFrame 'moved'
        foreach ($state in 'text','added','repeat','removed','scan','duplicate') {
            Invoke-RdfControl '下一項'
            $null=Wait-RdfElement '上一項'
            Start-Sleep -Milliseconds 270
            Save-RdfClientFrame $state
        }
        foreach ($label in '本頁差異*','全文差異*','比較捲軸*') {
            $control=Wait-RdfElement $label
            $bounds=$control.Current.BoundingRectangle
            if (!$control.Current.IsKeyboardFocusable -or $bounds.Width -le 0 -or $bounds.Height -le 0) {
                throw "Missing accessible comparison navigation $label"
            }
            Write-Output "Guide $($control.Current.Name) $($control.Current.ControlType.ProgrammaticName)"
        }
        # The synthetic file dialog can leave a background window inactive.
        # Restore winit's focus state on the test HWND, never desktop focus.
        Test-RdfTarget
        if (![RdfWindowCapture]::PostMessageW($window,134,1,[IntPtr]::Zero) -or
            ![RdfWindowCapture]::PostMessageW($window,7,0,[IntPtr]::Zero)) {
            throw 'Could not replay focus notifications for the comparison'
        }
        $rail=Wait-RdfElement '全文差異*'
        $rail.SetFocus()
        Start-Sleep -Milliseconds 240
        foreach ($step in @(
            @{key=36; item='1 / 7'; frame='home'},
            @{key=34; item='2 / 7'; frame='next-page'},
            @{key=40; item='2 / 7'; frame='first-change'},
            @{key=33; item='1 / 7'; frame='previous-page'},
            @{key=35; item='7 / 7'; frame='end'}
        )) {
            Send-RdfKey $step.key
            $null=Wait-RdfElement $step.item
            if ($step.key -eq 40) { $null=Wait-RdfElement '顯示全頁' }
            $rail=Wait-RdfElement '全文差異*'
            if (!$rail.Current.HasKeyboardFocus) {
                Save-RdfClientFrame 'rail-focus'
                throw "Comparison lost keyboard focus after $($step.frame)"
            }
            Write-Output "RDF $RunName - $($step.frame) focus $($rail.Current.HasKeyboardFocus)"
            Save-RdfClientFrame $step.frame
        }
        $dest=Join-Path $root "$RunName-比較報告.pdf"
        Save-RdfVerifiedCopy '另存報告…' $dest '開啟報告'
        Save-RdfClientFrame 'exported'
        if ($Compact) {
            Invoke-RdfControl '開啟報告'
            $null=Wait-RdfElement "$RunName-比較報告.pdf"
            $null=Wait-RdfElement '下一頁'
            Start-Sleep -Milliseconds 640
            Save-RdfClientFrame 'summary'
            Invoke-RdfControl '下一頁'
            $null=Wait-RdfElement '上一頁'
            Start-Sleep -Milliseconds 530
            Save-RdfClientFrame 'detail'
            Send-RdfKey 116  # F5 opens the outline, including in the compact reader.
            Send-RdfKey 35
            Send-RdfKey 38
            $null=Wait-RdfElement '*第 7 頁 · 第 1 層'
            Start-Sleep -Milliseconds 370
            Save-RdfClientFrame 'outline'
            Send-RdfKey 13
            Start-Sleep -Milliseconds 610
            $null=Wait-RdfElement 'PDF 第 7 頁*'
            Save-RdfClientFrame 'scan-link'
            Send-RdfKey 36
            Send-RdfKey 13
            Start-Sleep -Milliseconds 610
            $null=Wait-RdfElement 'PDF 第 1 頁*'
            Save-RdfClientFrame 'summary-link'
        } else {
            Invoke-RdfControl '返回比較'
            Invoke-RdfControl '找待覆核'
            $null=Wait-RdfElement '已覆核'
            Save-RdfClientFrame 'unchecked'
            Invoke-RdfControl '已覆核'
            $null=Wait-RdfElement '*待覆核 1'
            Save-RdfClientFrame 'checked'
            Invoke-RdfControl '調整配對*'
            Save-RdfClientFrame 'adjust'
            Send-RdfKey 27
            $null=Wait-RdfElement '下一項'
            Invoke-RdfControl '全部頁面'
            Save-RdfClientFrame 'all'
            Invoke-RdfControl '差異與覆核'
            Invoke-RdfControl '關閉'
            $null=Wait-RdfElement '下一頁'
            Save-RdfClientFrame 'done'
        }
        if ((Get-FileHash -LiteralPath $second).Hash -ne $secondHash -or (Get-FileHash -LiteralPath $doc).Hash -ne $before) { throw 'Inputs changed' }
    } elseif ($Case -in 'Rules','Detect') {
        if ($Case -eq 'Rules') {
            $null=Wait-RdfElement '*表單計算結果已過期'
            Save-RdfClientFrame 'stale'
            Invoke-RdfControl '核對並重算…'
            $null=Wait-RdfElement '重新計算'
            $null=Wait-RdfElement '本頁檢查結果'
            Save-RdfClientFrame 'proposal'
            Invoke-RdfControl '檢查本頁'
            $null=Wait-RdfElement '重新計算'
            Save-RdfClientFrame 'inspect'
            Invoke-RdfControl '取消'
            $null=Wait-RdfElement '*表單計算結果已過期'
            Save-RdfClientFrame 'unchanged'
            Invoke-RdfControl '核對並重算…'
            Invoke-RdfControl '重新計算'
        } else {
            Invoke-RdfControl '工具'
            Invoke-RdfControl '進階表單…'
            $null=Wait-RdfElement '全選建議'
            Save-RdfClientFrame 'suggested'
            Invoke-RdfControl '全選建議'
            $null=Wait-RdfElement '清除建議選取'
            Save-RdfClientFrame 'selected'
            Invoke-RdfControl '套用欄位'
        }
        $null=Wait-RdfElement '儲存'
        Save-RdfClientFrame 'updated'
        Invoke-RdfControl '編輯'
        Invoke-RdfHistory
        Invoke-RdfControl '閱讀'
        Send-RdfKey 117
        Save-RdfClientFrame 'field'
        Send-RdfKey 9
        Save-RdfClientFrame 'second-field'
        Send-RdfKey 27
        if ((Get-FileHash -LiteralPath $base).Hash -ne $before) { throw 'Form fixture changed' }
    } elseif ($Case -eq 'ExportOffice') {
        Invoke-RdfControl '工具'
        Save-RdfClientFrame 'tools'
        Invoke-RdfControl '匯出至 Office*'
        foreach ($format in ([ordered]@{Word='docx';Excel='xlsx';PowerPoint='pptx'}).GetEnumerator()) {
            if ($format.Key -ne 'Word') { Invoke-RdfControl $format.Key }
            $ext = $format.Value
            $null=Wait-RdfElement '建立預覽'
            Save-RdfClientFrame "$ext-format"
            Invoke-RdfControl '建立預覽'
            $null=Wait-RdfElement '另存副本…'
            Save-RdfClientFrame "$ext-preview"
            Send-RdfKey 39
            $null=Wait-RdfElement '原第 2 頁*'
            Save-RdfClientFrame "$ext-rotated"
            Send-RdfKey 37
            $null=Wait-RdfElement '原第 1 頁*'
            Save-RdfVerifiedCopy '另存副本…' (Join-Path $root "$RunName.$ext") '完成'
            Save-RdfClientFrame "$ext-saved"
        }
        Invoke-RdfControl '完成'
        $null=Wait-RdfElement '下一頁'
        Save-RdfClientFrame 'done'
    } elseif ($Case -in 'OptimizationSave','PrivacySave') {
        Invoke-RdfControl '工具'
        if ($Case -eq 'OptimizationSave') {
            Invoke-RdfControl '最佳化圖片*'
            $suffix='最佳化'
            $saveName='另存副本…'
        } else {
            Invoke-RdfControl '檢查隱私*'
            Invoke-RdfControl '全選可移除項目'
            $suffix='清理副本'
            $saveName='另存清理副本…'
        }
        $null=Wait-RdfElement $saveName
        Save-RdfClientFrame 'ready'
        Save-RdfVerifiedCopy $saveName (Join-Path $root "$RunName-$suffix.pdf") '開啟副本'
        Save-RdfClientFrame 'saved-copy'
        Invoke-RdfControl '開啟副本'
        $null=Wait-RdfElement "$RunName-$suffix.pdf"
        $null=Wait-RdfElement '下一頁'
        Start-Sleep -Milliseconds 520
        Save-RdfClientFrame 'reopened'
    } elseif ($Case -in 'Optimization','Privacy') {
        Invoke-RdfControl '工具'
        Save-RdfClientFrame 'tools'
        if ($Case -eq 'Optimization') {
            Invoke-RdfControl '最佳化圖片*'
            $null=Wait-RdfElement '另存副本…'
            Save-RdfClientFrame 'compare'
            Invoke-RdfControl '右下'
            Save-RdfClientFrame 'corner'
            Invoke-RdfControl '左上'
            Save-RdfClientFrame 'other'
            Invoke-RdfControl '關閉'
        } else {
            Invoke-RdfControl '檢查隱私*'
            $null=Wait-RdfElement '全選可移除項目'
            Save-RdfClientFrame 'inspect'
            Invoke-RdfControl '全選可移除項目'
            $null=Wait-RdfElement '取消全選'
            Save-RdfClientFrame 'all'
            Invoke-RdfControl '取消全選'
            $null=Wait-RdfElement '全選可移除項目'
            Save-RdfClientFrame 'clear'
            Invoke-RdfControl '取消'
        }
        $null=Wait-RdfElement '下一頁'
        Save-RdfClientFrame 'cancel'
    } elseif ($Case -in 'Picture','Paragraph') {
        if ($Case -eq 'Paragraph') {
            Invoke-RdfControl '下一頁'
            $null=Wait-RdfElement '上一頁'
            Start-Sleep -Milliseconds 350
            Save-RdfClientFrame 'before'
        }
        Invoke-RdfControl '選取物件'
        $null=Wait-RdfElement '下一個物件'
        Send-RdfKey 113
        if ($Case -eq 'Picture') {
            $null=Wait-RdfElement '裁切圖片'
            Save-RdfClientFrame 'selected'
            Invoke-RdfControl '裁切圖片'
            $null=Wait-RdfElement '左側裁去像素'
            Save-RdfClientFrame 'crop'
            Invoke-RdfControl '取消'
            $null=Wait-RdfElement '裁切圖片'
            Save-RdfClientFrame 'cancel'
            Invoke-RdfControl '裁切圖片'
            foreach ($side in ([ordered]@{'左'=11;'上'=12;'右'=33;'下'=8}).GetEnumerator()) {
                $name = "$($side.Key)側裁去像素"
                $field = Wait-RdfElement $name
                $field.SetFocus()
                $until=[datetime]::UtcNow.AddSeconds(3)
                do {
                    $field=Wait-RdfElement $name
                    if ($field.Current.HasKeyboardFocus) {break}
                } while ([datetime]::UtcNow -lt $until)
                if (!$field.Current.HasKeyboardFocus) {
                    Save-RdfClientFrame 'crop-focus'
                    throw "No keyboard focus in $name"
                }
                Send-RdfText ([string]$side.Value)
                Send-RdfKey 13
            }
            $null=Wait-RdfElement '76 × 60 px'
            Save-RdfClientFrame 'preview'
            Invoke-RdfControl '套用裁切'
        } else {
            Send-RdfKey 113
            Send-RdfKey 113
            $null=Wait-RdfElement '編輯原文'
            Save-RdfClientFrame 'selected'
            Send-RdfKey 13
            $null=Wait-RdfElement '段落'
            Save-RdfClientFrame 'line'
            Invoke-RdfControl '段落'
            Invoke-RdfControl '一併編輯相鄰的*'
            Invoke-RdfControl '置中'
            Save-RdfClientFrame 'center'
            Invoke-RdfControl '預覽排版'
            $null=Wait-RdfElement '排版預覽*'
            Save-RdfClientFrame 'preview'
            Invoke-RdfControl '套用'
        }
        Invoke-RdfHistory
        if ((Get-FileHash -LiteralPath $base).Hash -ne $before) { throw 'Source changed during editing' }
    } elseif ($Case -eq 'Accessible') {
        Send-RdfKey 118
        $page=Wait-RdfElement 'PDF 第 1 頁*'
        Write-Output "Page = $($page.Current.Name) / $($page.Current.ControlType.ProgrammaticName) / Focus $($page.Current.HasKeyboardFocus)"
        $pattern = $null
        if (!$page.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern, [ref]$pattern)) {
            throw 'No UI Automation text provider'
        }
        $body=$pattern.DocumentRange.GetText(-1)
        $heading='A walk by the water'
        $offset=$body.IndexOf($heading,[StringComparison]::Ordinal)
        if ($offset -lt 0) {throw 'Missing synthetic heading in PDF text range'}
        # Move over the actual document by character, like a reading client.
        $match=$pattern.DocumentRange.Clone()
        $startEdge=[System.Windows.Automation.Text.TextPatternRangeEndpoint]::Start
        $endEdge=[System.Windows.Automation.Text.TextPatternRangeEndpoint]::End
        $character=[System.Windows.Automation.Text.TextUnit]::Character
        $null=$match.MoveEndpointByUnit($startEdge,$character,$offset)
        $match.MoveEndpointByRange($endEdge,$match,$startEdge)
        $null=$match.MoveEndpointByUnit($endEdge,$character,$heading.Length)
        if ($match.GetText(-1) -cne $heading) {throw "Wrong text at $offset = $($match.GetText(-1))"}
        $areas=$match.GetBoundingRectangles()
        Write-Output "PDF text $($body.Length) chars / $($areas.Length) line rectangles / $($pattern.SupportedTextSelection)"
        if (!$areas.Length -or $areas[0].Width -le 0) { throw 'Missing accessible text location' }
        Save-RdfClientFrame 'caret'
        # Plain arrows after F7 must expose a complete passage as a distinct
        # native text control. Check the real headings, order and reverse key.
        if (!$page.Current.HasKeyboardFocus) { throw 'F7 did not focus the PDF reading area' }
        $lastId=''
        foreach ($step in @(
            @{Key=39; Name='COASTAL FIELD NOTES*01'; Frame='first-block'},
            @{Key=39; Name=$heading; Frame='heading'},
            @{Key=39; Name='A short guide to recording the morning tide.'; Frame='paragraph'},
            @{Key=37; Name=$heading; Frame='previous-block'}
        )) {
            Send-RdfKey $step.Key
            $reading=Wait-RdfElement $step.Name
            $thisId=$reading.GetRuntimeId() -join '.'
            Write-Output "Paragraph = $($reading.Current.Name) / $($reading.Current.ControlType.ProgrammaticName) / Focus $($reading.Current.HasKeyboardFocus)"
            if ($reading.Current.ControlType -ne [System.Windows.Automation.ControlType]::Text -or
                !$reading.Current.IsKeyboardFocusable -or !$thisId -or $thisId -eq $lastId -or
                !$reading.Current.HasKeyboardFocus) {
                throw 'The keyboard paragraph did not expose its full text as a new focus target'
            }
            $lastId=$thisId
            Save-RdfClientFrame $step.Frame
        }
        if ($pattern.DocumentRange.GetText(-1) -cne $body) {throw 'Reading a paragraph changed the page text'}
        $match.Select()
        Start-Sleep -Milliseconds 460
        $current=$pattern.GetSelection()
        if (!$current.Count -or $current[0].GetText(-1) -ne 'A walk by the water') {throw 'Failed to read the requested selection back'}
        Save-RdfClientFrame 'range'
        $link=Wait-RdfElement '前往第 3 頁'
        Write-Output "Link $($link.Current.Name) / $($link.Current.ControlType.ProgrammaticName)"
        Send-RdfKey 9
        Save-RdfClientFrame 'focus-link'
        Send-RdfKey 13
        $null=Wait-RdfElement 'PDF 第 3 頁*'
        Save-RdfClientFrame 'destination'
        if ($Compact) {
            Invoke-RdfControl '上一頁'
            $null=Wait-RdfElement 'PDF 第 2 頁*'
            Invoke-RdfControl '上一頁'
        } else { Invoke-RdfControl '返回' }
        $null=Wait-RdfElement 'PDF 第 1 頁*'
        Send-RdfKey 115
        Send-RdfKey 35
        Send-RdfKey 38
        Save-RdfClientFrame 'thumb'
        Send-RdfKey 13
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'sheet'
        Invoke-RdfControl '上一頁'
        $null=Wait-RdfElement 'PDF 第 1 頁*'
        Send-RdfKey 118
        $lastId=''
        foreach ($step in @(
            @{Key=40; Name='COASTAL FIELD NOTES*01'; Frame='down-heading'},
            @{Key=40; Name=$heading},
            @{Key=40; Name='A short guide to recording the morning tide.'},
            @{Key=40; Name='01*Jump to page 3'},
            @{Key=40; Name='02*View the route at page width'},
            @{Key=40; Name='03*Visit the field notebook'},
            @{Key=40; Name='04*Local file link'},
            @{Key=40; Name='FIELD TIP'},
            @{Key=40; Name='Start at the old stone pier and follow the path.'; Frame='last-p1'},
            @{Key=40; Name='COASTAL FIELD NOTES*02'; Frame='first-p2'},
            @{Key=40; Name='Along the breakwater'; Frame='second-p2'},
            @{Key=38; Name='COASTAL FIELD NOTES*02'},
            @{Key=38; Name='Start at the old stone pier and follow the path.'; Frame='back-p1'},
            @{Key=39; Name='COASTAL FIELD NOTES*02'; Frame='right-p2'},
            @{Key=37; Name='Start at the old stone pier and follow the path.'; Frame='left-p1'},
            @{Key=34; Name='COASTAL FIELD NOTES*02'; Frame='page-down'},
            @{Key=33; Name='COASTAL FIELD NOTES*01'; Frame='page-up'}
        )) {
            Send-RdfKey $step.Key
            $reading=Wait-RdfElement $step.Name
            $thisId=$reading.GetRuntimeId() -join '.'
            Write-Output "Read $($step.Key) $($reading.Current.Name) Focus $($reading.Current.HasKeyboardFocus)"
            if ($reading.Current.ControlType -ne [System.Windows.Automation.ControlType]::Text -or
                !$reading.Current.IsKeyboardFocusable -or !$thisId -or $thisId -eq $lastId -or
                !$reading.Current.HasKeyboardFocus) {
                throw 'Cross-page paragraph lost focus'
            }
            $lastId=$thisId
            if ($step.Frame) { Save-RdfClientFrame $step.Frame }
        }
    } elseif ($Case -in 'Appearance','AppearanceAgain') {
        Invoke-RdfControl '外觀'
        $null=Wait-RdfElement '深色紙張'
        if ($Case -eq 'Appearance') {
            Invoke-RdfControl '深色紙張'
            Start-Sleep -Milliseconds 500
            Save-RdfClientFrame 'night'
            Invoke-RdfControl '外觀'
            Invoke-RdfControl '高對比'
            Start-Sleep -Milliseconds 500
            Save-RdfClientFrame 'contrast'
        } else {
            Invoke-RdfControl '原色'
            Start-Sleep -Milliseconds 500
            Save-RdfClientFrame 'original'
        }
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '單欄閱讀'
        $column=Wait-RdfElement '單欄閱讀正文'
        $pattern=$null
        if (!$column.TryGetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern,[ref]$pattern) -or
            $pattern.DocumentRange.GetText(-1) -notmatch 'A walk by the water') { throw 'Column text not available to assistive tools' }
        Write-Output "Column = $($column.Current.Name) / $($column.Current.ControlType.ProgrammaticName)"
        if ($Case -eq 'Appearance') {
            Invoke-RdfControl '放大字級'
            Invoke-RdfControl '放大字級'
        }
        $null=Wait-RdfElement '還原字級 · 目前 24'
        Save-RdfClientFrame 'column'
        if ($Case -eq 'AppearanceAgain') { Invoke-RdfControl '還原字級*' }
        Send-RdfKey 34
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'page2'
        Invoke-RdfControl '返回原頁'
        $null=Wait-RdfElement 'PDF 第 2 頁*'
        Save-RdfClientFrame 'back'
    } elseif ($Case -eq 'Speech') {
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '朗讀控制列'
        $null=Wait-RdfElement '播放朗讀'
        Save-RdfClientFrame 'controls'
        Invoke-RdfControl '播放朗讀'
        $wave = Wait-RdfElement '靜音驗證*WAV*KiB*'
        if ($wave.Current.Name -match '無訊號') {throw 'Empty audio signal'}
        Write-Output $wave.Current.Name
        Save-RdfClientFrame 'wave'
        Send-RdfKey 119
        $null=Wait-RdfElement '繼續朗讀'
        Save-RdfClientFrame 'paused'
        $rate=Wait-RdfElement '朗讀語速*'
        $rate.SetFocus()
        Start-Sleep -Milliseconds 420
        Write-Output "Voice rate focus $($rate.Current.HasKeyboardFocus) before arrow"
        Send-RdfKey 40
        $null=Wait-RdfElement '朗讀語速 · 125%'
        Save-RdfClientFrame 'speed'
        Invoke-RdfControl '繼續朗讀'
        $null=Wait-RdfElement '暫停朗讀'
        Invoke-RdfControl '停止朗讀'
        $null=Wait-RdfElement '播放朗讀'
        Save-RdfClientFrame 'stopped'
        Invoke-RdfControl '停止並關閉朗讀'
        Save-RdfClientFrame 'closed'
    } elseif ($Case -eq 'Organizer') {
        Invoke-RdfControl '整理*'
        $null = Wait-RdfElement '移至最後'
        Save-RdfClientFrame 'grid'
        Invoke-RdfControl '合併'
        $null = Wait-RdfElement '加入 PDF'
        Save-RdfClientFrame 'merge'
        Invoke-RdfControl '分割'
        Invoke-RdfControl '每 N 頁'
        $null = Wait-RdfElement '*7 份 PDF*'
        Save-RdfClientFrame 'split'
        Invoke-RdfControl '重排'
        Invoke-RdfControl '移至最後'
        $null = Wait-RdfElement '復原'
        Save-RdfClientFrame 'moved'
        Invoke-RdfControl '返回文件'
        Invoke-RdfControl '整理*'
        Invoke-RdfControl '復原'
        $null = Wait-RdfElement '重做'
        Save-RdfClientFrame 'undo'
        Invoke-RdfControl '重做'
        $null = Wait-RdfElement '復原'
        Save-RdfClientFrame 'redo'
    } elseif ($Case -eq 'Facing') {
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '對頁'
        Save-RdfClientFrame 'pair'
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '封面獨立顯示'
        Save-RdfClientFrame 'cover'
        Invoke-RdfControl '下一頁'
        Assert-RdfMiddlePage
        Save-RdfClientFrame 'inside'
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '連續對頁'
        Save-RdfClientFrame 'scrolling'
        Invoke-RdfControl '檢視'
        Invoke-RdfControl '全螢幕閱讀'
        $null = Wait-RdfElement '退出全螢幕'
        Save-RdfClientFrame 'full'
        Send-RdfKey 27
        $null = Wait-RdfElement '檢視'
        Save-RdfClientFrame 'exit'
    } elseif ($Case -eq 'Preview') {
        Invoke-RdfControl '檔案'
        Invoke-RdfControl '列印預覽*'
        $null = Wait-RdfElement '列印…'
        Save-RdfClientFrame 'ordinary'
        Invoke-RdfControl '每張多頁'
        $null = Wait-RdfElement '從右至左'
        $null = Wait-RdfElement '*共 4 面*'
        Save-RdfClientFrame 'multiple'
        Invoke-RdfControl '書冊'
        $null = Wait-RdfElement '*留白*1'
        Save-RdfClientFrame 'booklet'
        Invoke-RdfControl '下一面'
        $null = Wait-RdfElement '*背面*2*7*'
        Save-RdfClientFrame 'back'
        Invoke-RdfControl '海報分頁'
        $null = Wait-RdfElement '*欄*'
        Save-RdfClientFrame 'poster'
        Invoke-RdfControl '選取區'
        $null = Wait-RdfElement '*框選列印範圍*'
        Save-RdfClientFrame 'region'
        Invoke-RdfControl '取消'
        $null = Wait-RdfElement '檢視'
        Save-RdfClientFrame 'cancel'
    } elseif ($Case -eq 'Marks') {
        Invoke-RdfControl '填寫與簽名'
        $null = Wait-RdfElement '匯入圖片*'
        Save-RdfClientFrame 'signature'
        Invoke-RdfControl '簡簽'
        Save-RdfClientFrame 'initials'
        Invoke-RdfControl '常用資料'
        $null = Wait-RdfElement '電話'
        Invoke-RdfControl '地址'
        Save-RdfClientFrame 'address'
        Invoke-RdfControl '填表符號'
        $null = Wait-RdfElement '放到頁面'
        Save-RdfClientFrame 'symbols'
        Invoke-RdfControl '放到頁面'
        $null = Wait-RdfElement '取消放置'
        Save-RdfClientFrame 'placing'
        Invoke-RdfControl '取消放置'
        Save-RdfClientFrame 'cancel'
        $savedItems = Join-Path $settings 'fill-and-sign'
        if ((Test-Path -LiteralPath $savedItems) -and (Get-ChildItem -LiteralPath $savedItems -File)) {
            throw 'Unexpectedly saved an item'
        }
    } elseif ($Case -eq 'Review') {
        Invoke-RdfControl '批註'
        $null=Wait-RdfElement '匯出摘要'
        $null=Wait-RdfElement '回覆'
        Save-RdfClientFrame 'list'
        Invoke-RdfControl '回覆'
        $null=Wait-RdfElement '取消'
        Save-RdfClientFrame 'reply'
        Invoke-RdfControl '取消'
        $null=Wait-RdfElement '匯出摘要'
        Save-RdfClientFrame 'cancel'
    } elseif ($Case -eq 'Conditions') {
        Invoke-RdfControl '搜尋'
        Send-RdfSearchField '搜尋文件內容' 'Monday'
        Send-RdfKey 13
        $null=Wait-RdfElement '*7 筆*'
        Invoke-RdfControl '區分大小寫'
        Invoke-RdfControl '完整字詞'
        Save-RdfClientFrame 'terms'
        Invoke-RdfControl '搜尋多份 PDF*'
        $null=Wait-RdfElement '選取 PDF*'
        Save-RdfClientFrame 'files'
        Invoke-RdfControl '關閉'
        $null=Wait-RdfElement '區分大小寫'
    } elseif ($Case -in 'One', 'Batch') {
        Invoke-RdfControl '搜尋'
        Send-RdfSearchField '搜尋文件內容' 'Monday'
        Send-RdfKey 13
        $null = Wait-RdfElement '*7 筆*'
        Send-RdfKey 114
        Save-RdfClientFrame 'second'
        Invoke-RdfControl '取代文字*Ctrl+H'
        Send-RdfSearchField '取代為' 'Friday'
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
        # A successful PostMessage is not a selection. Only retry if the same
        # synthetic page still exposes the enabled, unselected copy control.
        Start-Sleep -Milliseconds 760
        Test-RdfTarget
        $idle = [System.Windows.Automation.PropertyCondition]::new(
            [System.Windows.Automation.AutomationElement]::NameProperty,'複製本頁文字')
        $reader = [System.Windows.Automation.AutomationElement]::FromHandle($window)
        $idleButton = $reader.FindFirst([System.Windows.Automation.TreeScope]::Descendants,$idle)
        if ($idleButton -and $idleButton.Current.IsEnabled) {
            Write-Warning "RDF $RunName - synthetic word selection missed, retrying once"
            Test-RdfTarget
            if (![RdfWindowCapture]::SelectWord($window,[int](554*$scale),[int](425*$scale))) {throw 'Retry failed'}
        }
        $null = Wait-RdfElement '複製所選文字'
        Save-RdfClientFrame 'selection'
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
    if ($Case -eq 'Zoom') {
        function Get-RdfZoom {
            $field=Wait-RdfElement '縮放百分比'
            $pattern=$field.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
            return $pattern.Current.Value
        }
        function Assert-RdfZoom ([string]$expected) {
            $until=[datetime]::UtcNow.AddSeconds(5)
            do {
                $actual=Get-RdfZoom
                if ($actual -eq $expected) {return}
            } while ([datetime]::UtcNow -lt $until)
            Save-RdfClientFrame 'unexpected-zoom'
            throw "Expected $expected but the toolbar reports $actual"
        }
        function Edit-RdfZoom ([string]$value, [int]$key=13) {
            Test-RdfTarget
            # The AccessKit field can have a different location in compact mode.
            # Don't send Enter to the previous button if focus hasn't moved yet.
            $field=Wait-RdfElement '縮放百分比'
            $field.SetFocus()
            $deadline=[datetime]::UtcNow.AddSeconds(3)
            do {
                $field=Wait-RdfElement '縮放百分比'
                if ($field.Current.HasKeyboardFocus) {break}
            } while ([datetime]::UtcNow -lt $deadline)
            if (!$field.Current.HasKeyboardFocus) {
                Save-RdfClientFrame 'zoom-focus'
                throw 'The zoom input did not receive keyboard focus'
            }
            Send-RdfText $value
            Assert-RdfZoom $value
            Send-RdfKey $key
            Send-RdfPointer 475 8 0x200
        }
        $fit=Get-RdfZoom
        if ($fit -notmatch '^[0-9]+(\.[0-9]+)?%$') { throw "Missing initial zoom level: $fit" }
        Invoke-RdfControl '常用縮放比例'
        foreach($n in 10,25,50,75,100,125,150,175,200,250,300,400,600,800) {
            $null=Wait-RdfElement "$n%"
        }
        Save-RdfClientFrame 'presets'
        Invoke-RdfControl '125%'
        Assert-RdfZoom '125%'
        Save-RdfClientFrame 'preset'
        Invoke-RdfControl '放大文件'
        Assert-RdfZoom '156.3%'
        Save-RdfClientFrame 'plus'
        Invoke-RdfControl '縮小文件'
        Assert-RdfZoom '125%'
        Save-RdfClientFrame 'minus'
        Edit-RdfZoom '137.5%'
        Assert-RdfZoom '137.5%'
        Save-RdfClientFrame 'custom'
        Edit-RdfZoom '250' 27
        Assert-RdfZoom '137.5%'
        Save-RdfClientFrame 'cancel'
        Edit-RdfZoom '900'
        Assert-RdfZoom '900'
        Save-RdfClientFrame 'invalid'
        Send-RdfText '100'
        Send-RdfKey 13
        Assert-RdfZoom '100%'
        Save-RdfClientFrame 'corrected'
        Invoke-RdfControl '頁寬'
        Save-RdfClientFrame 'width'
        if ((Get-RdfZoom) -eq $fit) {throw 'Fit Width did not update the zoom display'}
        Invoke-RdfControl '全頁'
        Assert-RdfZoom $fit
        Save-RdfClientFrame 'page'
        Edit-RdfZoom '125' 9
        Assert-RdfZoom '125%'
        Save-RdfClientFrame 'tab'
        Invoke-RdfControl '下一頁'
        Assert-RdfMiddlePage
        Assert-RdfZoom '125%'
        Save-RdfClientFrame 'next'
        Invoke-RdfControl '收合側欄'
        Assert-RdfZoom '125%'
        Save-RdfClientFrame 'wide'
        Invoke-RdfControl '顯示頁面'
        Assert-RdfZoom '125%'
        Save-RdfClientFrame 'restored'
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
    if ($Case -in 'One','Batch','Color','SavedColor','Across','Organizer','Picture','Paragraph','Detect','Rules'){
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
    if ($Case -in 'Guard','GuardCancel') {
        foreach ($stateFile in (Get-ChildItem -LiteralPath $settings -File)) {
            if ([IO.File]::ReadAllText($stateFile.FullName).Contains("$RunName-new.pdf")) {
                throw 'The isolated filename entered regular application state'
            }
        }
    }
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
        if ($Case -in 'Compare','Guard','GuardCancel','Trust','TrustChanged','Selective' -and $proc.MainWindowHandle -eq $window) {
            Send-RdfKey 27
            Start-Sleep -Milliseconds 360
        }
        $null = $proc.CloseMainWindow()
        if (!$proc.WaitForExit(1500)) {
            Write-Warning "The test window for $doc has unsaved changes and remains open."
        }
    }
    $proc.Dispose()
}
