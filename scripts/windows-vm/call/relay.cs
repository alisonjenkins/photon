// Makes the test machine's own localhost lead to the host's, as the call service hands out
// localhost addresses. QEMU's user network shows the host at 10.0.2.2. Kept to C# 5, the
// newest that Windows PowerShell compiles.
using System;
using System.Collections.Generic;
using System.Net;
using System.Net.Sockets;
using System.Threading;

namespace Photon
{
    public static class Relay
    {
        static readonly IPAddress Host = IPAddress.Parse("10.0.2.2");
        const int BufferBytes = 1 << 20;
        // Without this, Windows fails the next receive once a peer's port has closed.
        const int SioUdpConnReset = -1744830452;

        static readonly Dictionary<int, int> tcpConnections = new Dictionary<int, int>();
        static int udpToHost;
        static int udpToGuest;

        // False drops every packet, which leaves signing in and joining untouched.
        public static volatile bool UdpOpen = true;

        public static int UdpToHost { get { return Volatile.Read(ref udpToHost); } }
        public static int UdpToGuest { get { return Volatile.Read(ref udpToGuest); } }

        public static int TcpConnections(int port)
        {
            lock (tcpConnections)
            {
                int count;
                return tcpConnections.TryGetValue(port, out count) ? count : 0;
            }
        }

        public static void Tcp(int port)
        {
            foreach (IPAddress address in new[] { IPAddress.Loopback, IPAddress.IPv6Loopback })
            {
                TcpListener listener = new TcpListener(address, port);
                listener.Start();
                Run(delegate
                {
                    while (true)
                    {
                        TcpClient near = listener.AcceptTcpClient();
                        Run(delegate { Join(near, port); });
                    }
                });
            }
        }

        static void Join(TcpClient near, int port)
        {
            TcpClient far = new TcpClient();
            try
            {
                near.NoDelay = true;
                far.NoDelay = true;
                far.Connect(Host, port);
            }
            catch (SocketException)
            {
                near.Close();
                far.Close();
                return;
            }
            lock (tcpConnections)
            {
                int count;
                tcpConnections.TryGetValue(port, out count);
                tcpConnections[port] = count + 1;
            }
            Run(delegate { Copy(near, far); });
            Copy(far, near);
        }

        static void Copy(TcpClient from, TcpClient to)
        {
            try
            {
                from.GetStream().CopyTo(to.GetStream());
                to.Client.Shutdown(SocketShutdown.Send);
            }
            catch (Exception)
            {
                // Either end going away ends both.
                from.Close();
                to.Close();
            }
        }

        // The far side tells clients apart by port, so each gets a socket of its own.
        public static void Udp(int port)
        {
            Socket near = UdpSocket();
            near.Bind(new IPEndPoint(IPAddress.Loopback, port));
            Dictionary<EndPoint, Socket> clients = new Dictionary<EndPoint, Socket>();
            Run(delegate
            {
                byte[] packet = new byte[65536];
                while (true)
                {
                    EndPoint client = new IPEndPoint(IPAddress.Any, 0);
                    int length = near.ReceiveFrom(packet, ref client);
                    if (!UdpOpen) { continue; }
                    Socket far;
                    if (!clients.TryGetValue(client, out far))
                    {
                        far = UdpSocket();
                        far.Connect(new IPEndPoint(Host, port));
                        clients[client] = far;
                        Socket opened = far;
                        Run(delegate { Return(opened, near, client); });
                    }
                    far.Send(packet, length, SocketFlags.None);
                    Interlocked.Increment(ref udpToHost);
                }
            });
        }

        static void Return(Socket far, Socket near, EndPoint client)
        {
            byte[] packet = new byte[65536];
            while (true)
            {
                int length = far.Receive(packet);
                if (!UdpOpen) { continue; }
                near.SendTo(packet, length, SocketFlags.None, client);
                Interlocked.Increment(ref udpToGuest);
            }
        }

        static Socket UdpSocket()
        {
            Socket socket = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp);
            socket.ReceiveBufferSize = BufferBytes;
            socket.SendBufferSize = BufferBytes;
            socket.IOControl(SioUdpConnReset, new byte[4], null);
            return socket;
        }

        static void Run(ThreadStart work)
        {
            Thread thread = new Thread(work);
            thread.IsBackground = true;
            thread.Start();
        }
    }
}
