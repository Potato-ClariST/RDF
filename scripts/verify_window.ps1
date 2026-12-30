# Windows verification only. Use client pixels from the launched process,
# independent of overlapping windows and the desktop scale.
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class RdfWindowCapture {
    [DllImport("user32.dll",CharSet=CharSet.Unicode,EntryPoint="SendMessageTimeoutW")] private static extern IntPtr SetFixtureName(IntPtr hwnd,uint msg,int len,string text,uint flags,int wait,out IntPtr result);
    public static bool ConfirmFixture(IntPtr dialog, uint pid, string source) {
        if (!System.IO.File.Exists(source)) return false;
        bool folder=false;
        IntPtr open=IntPtr.Zero, edit=IntPtr.Zero;
        EnumChildWindows(dialog,delegate(IntPtr child, IntPtr unused){
            uint owner;
            if (GetWindowThreadProcessId(child,out owner)==0 || owner!=pid) return true;
            var kind = new System.Text.StringBuilder(128);
            GetClassName(child,kind,kind.Capacity);
            var id=GetDlgCtrlID(child);
            if (id==1 && kind.ToString()=="Button") open=child;
            // Windows uses a different combobox edit ID in Open and Save As.
            if (id==1148 && kind.ToString()=="Edit") edit=child;
            if (kind.ToString()=="ToolbarWindow32")
                folder |= ReadValue(child).EndsWith(System.IO.Path.GetDirectoryName(source),StringComparison.OrdinalIgnoreCase);
            return true;
        },IntPtr.Zero);
        if (!folder || edit==IntPtr.Zero || open==IntPtr.Zero) return false;
        IntPtr result;
        var fileName=System.IO.Path.GetFileName(source);
        return SetFixtureName(edit,12,0,fileName,2,1000,out result)!=IntPtr.Zero
            && ReadValue(edit)==fileName && PostMessageW(open,245,0,IntPtr.Zero);
    }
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
        // egui-winit ignores buttons after CursorLeft until winit reports a
        // distinct move. Keep the two clicks in one compact, HWND-only burst.
        int xy=x+(y<<16);
        if (!PostMessageW(handle,512,0,new IntPtr(xy-1))) return false;
        for(int k=0; k<2; k++) {
            if (!PostMessageW(handle,512,0,new IntPtr(xy)) ||
                !PostMessageW(handle,513,1,new IntPtr(xy))) return false;
            bool moved=PostMessageW(handle,512,1,new IntPtr(xy+1));
            bool released=PostMessageW(handle,514,0,new IntPtr(xy+1));
            if (!moved || !released) return false;
        }
        return true;
    }
    // Keep the three egui inputs on distinct frames, all on the same HWND.
    // On a background window Windows queues MouseLeave on the first move.
    // Queue winit redraws with the input so it sees a press, then a held move,
    // then a release before the real cursor position can clear the drag target.
    public static bool DragHeader(IntPtr hwnd, uint pid, int x0, int y0, int x1, int y1, bool interrupt) {
        const uint Active=134, Focus=7, Blur=8, Paint=15, Move=512, Down=513, Up=514;
        uint owner;
        int start=x0+(y0<<16), end=x1+(y1<<16);
        // Real drags are cancelled on lost focus. Replay the two focus
        // notifications to this test HWND without changing the desktop's
        // foreground window or moving the system pointer.
        if (GetWindowThreadProcessId(hwnd,out owner)==0 || owner!=pid ||
            !PostMessageW(hwnd,Active,1,IntPtr.Zero) ||
            !PostMessageW(hwnd,Focus,0,IntPtr.Zero) ||
            !PostMessageW(hwnd,Paint,0,IntPtr.Zero) ||
            !PostMessageW(hwnd,Move,0,new IntPtr(start-1)) ||
            !PostMessageW(hwnd,Move,0,new IntPtr(start)) ||
            !PostMessageW(hwnd,Down,1,new IntPtr(start))) return false;
        // Keep the last move and the release in one input frame. The saved
        // mask must reach the release, even if the last preview only got halfway.
        int middle=(x0+x1)/2+(((y0+y1)/2)<<16);
        bool moved=PostMessageW(hwnd,Paint,0,IntPtr.Zero) &&
            PostMessageW(hwnd,Move,1,new IntPtr(middle)) &&
            PostMessageW(hwnd,Paint,0,IntPtr.Zero) &&
            PostMessageW(hwnd,Move,1,new IntPtr(end));
        if (interrupt) moved = moved && PostMessageW(hwnd,Blur,0,IntPtr.Zero);
        if (GetWindowThreadProcessId(hwnd,out owner)==0 || owner!=pid) return false;
        bool released=PostMessageW(hwnd,Up,0,new IntPtr(end));
        bool restored = !interrupt || (PostMessageW(hwnd,Paint,0,IntPtr.Zero) &&
            PostMessageW(hwnd,Focus,0,IntPtr.Zero));
        return moved && released && restored;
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

function Save-RdfWindowFrame {
    param(
        [System.Diagnostics.Process]$Process,
        [IntPtr]$Window,
        [string]$Destination
    )
    $Process.Refresh()
    $owner=[uint32]0
    if ($Process.HasExited -or !$Window -or $Process.MainWindowHandle -ne $Window -or
        ![RdfWindowCapture]::GetWindowThreadProcessId($Window,[ref]$owner) -or $owner -ne $Process.Id) {
        throw 'Lost the verification window'
    }
    $prev=[RdfWindowCapture]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
    try {
        $rect=[RdfWindowCapture+RECT]::new()
        if(![RdfWindowCapture]::GetClientRect($Window,[ref]$rect)){throw 'Invalid handle'}
        $image=[System.Drawing.Bitmap]::new($rect.r,$rect.b,[System.Drawing.Imaging.PixelFormat]::Format24bppRgb)
        try {
            $g=[System.Drawing.Graphics]::FromImage($image)
            $h=$g.GetHdc()
            try {
                if(![RdfWindowCapture]::PrintWindow($Window,$h,3)){throw 'No rendered frame'}
            } finally {
                $g.ReleaseHdc($h)
                $g.Dispose()
            }
            $image.Save($Destination,[System.Drawing.Imaging.ImageFormat]::Png)
            Write-Output "Captured $([IO.Path]::GetFileName($Destination)) $($image.Width) x $($image.Height)"
        } finally {
            $image.Dispose()
        }
    } finally {
        $null=[RdfWindowCapture]::SetThreadDpiAwarenessContext($prev)
    }
}
