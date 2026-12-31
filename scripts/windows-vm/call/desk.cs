// What a person does at the desk: types, looks at the screen, and has something moving on it.
using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

namespace Photon {
    public static class Desk {
        [StructLayout(LayoutKind.Sequential)]
        struct Key { public ushort Virtual; public ushort Scan; public uint Flags; public uint Time; public IntPtr Extra; }

        // The mouse's part of the union is the largest one, and sets the size Windows checks.
        [StructLayout(LayoutKind.Explicit, Size = 40)]
        struct Input { [FieldOffset(0)] public uint Type; [FieldOffset(8)] public Key Key; }

        const uint Keyboard = 1, KeyUp = 2;
        const byte Shift = 0x10, Control = 0x11, Alt = 0x12;

        [DllImport("user32.dll", SetLastError = true)] static extern uint SendInput(uint count, Input[] inputs, int size);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern short VkKeyScanW(char letter);
        [DllImport("user32.dll")] static extern uint MapVirtualKeyW(uint code, uint kind);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string kind, string title);
        [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
        [DllImport("user32.dll")] static extern bool AttachThreadInput(uint from, uint to, bool attach);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, IntPtr process);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr window, StringBuilder text, int size);
        [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();

        static void Press(byte key, bool down) {
            var input = new Input { Type = Keyboard };
            input.Key.Virtual = key;
            input.Key.Scan = (ushort)MapVirtualKeyW(key, 0);
            input.Key.Flags = down ? 0 : KeyUp;
            if (SendInput(1, new[] { input }, Marshal.SizeOf(typeof(Input))) != 1)
                throw new Win32Exception(Marshal.GetLastWin32Error(), "Windows refused a key press");
            Thread.Sleep(15);
        }

        static void Tap(byte key, params byte[] held) {
            foreach (var each in held) Press(each, true);
            Press(key, true);
            Press(key, false);
            Array.Reverse(held);
            foreach (var each in held) Press(each, false);
        }

        // By its title: the app also has an empty window that only receives messages, and that is
        // the one Windows names as its main window.
        public static IntPtr Titled(string title) { return FindWindowW(null, title); }

        // Windows ignores a program that asks for the front unless it already shares the
        // keyboard with whichever window has it. Its question about a new network does not let
        // go even then, so Escape answers it: the machine stays hidden from the network.
        public static void Front(IntPtr window) {
            for (var tries = 0; GetForegroundWindow() != window; tries++) {
                if (tries == 20) throw new InvalidOperationException("the front window is still " + FrontTitle());
                if (FrontTitle() == "'Networks'") {
                    Named("Escape");
                    Thread.Sleep(250);
                    continue;
                }
                var mine = GetCurrentThreadId();
                var theirs = GetWindowThreadProcessId(GetForegroundWindow(), IntPtr.Zero);
                AttachThreadInput(mine, theirs, true);
                SetForegroundWindow(window);
                AttachThreadInput(mine, theirs, false);
                Thread.Sleep(250);
            }
        }

        public static string FrontTitle() {
            var text = new StringBuilder(200);
            GetWindowTextW(GetForegroundWindow(), text, text.Capacity);
            return "'" + text + "'";
        }

        public static void Text(string text) {
            foreach (var letter in text) {
                var code = VkKeyScanW(letter);
                if (code == -1) throw new ArgumentException("this keyboard has no key for '" + letter + "'");
                if ((code & 0x100) != 0) Tap((byte)code, Shift);
                else Tap((byte)code);
            }
        }

        public static void Named(string key) { Tap((byte)(Keys)Enum.Parse(typeof(Keys), key)); }
        public static void WithControl(string key) { Tap((byte)(Keys)Enum.Parse(typeof(Keys), key), Control); }
        public static void WithControlShift(string key) { Tap((byte)(Keys)Enum.Parse(typeof(Keys), key), Control, Shift); }
        public static void CloseFront() { Tap((byte)Keys.F4, Alt); }

        public static void Picture(string path) {
            using (var bitmap = new Bitmap(Screen.PrimaryScreen.Bounds.Width, Screen.PrimaryScreen.Bounds.Height)) {
                using (var graphics = Graphics.FromImage(bitmap)) graphics.CopyFromScreen(0, 0, 0, 0, bitmap.Size);
                bitmap.Save(path, ImageFormat.Png);
            }
        }

        // Windows hands over a new picture of the screen only when something on it changed.
        class Clock : Form {
            int colour;
            public Clock() {
                FormBorderStyle = FormBorderStyle.None;
                StartPosition = FormStartPosition.Manual;
                Size = new Size(120, 40);
                Location = new Point(Screen.PrimaryScreen.Bounds.Width - 130, 4);
                ShowInTaskbar = false;
                TopMost = true;
                var timer = new System.Windows.Forms.Timer { Interval = 40 };
                timer.Tick += delegate { colour = (colour + 24) % 256; BackColor = Color.FromArgb(colour, 255 - colour, 128); };
                timer.Start();
            }
            protected override bool ShowWithoutActivation { get { return true; } }
        }

        public static void KeepMoving() {
            var thread = new Thread(() => Application.Run(new Clock())) { IsBackground = true };
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
        }
    }
}
