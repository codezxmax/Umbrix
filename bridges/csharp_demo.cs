// Demo real: llamar a Umbrix desde C# (.NET) usando P/Invoke y umbrix_ffi.dll
using System;
using System.Runtime.InteropServices;

class UmbrixCSharpDemo
{
    [DllImport("umbrix_ffi.dll", CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr umbrix_eval_c([MarshalAs(UnmanagedType.LPUTF8Str)] string source);

    [DllImport("umbrix_ffi.dll", CallingConvention = CallingConvention.Cdecl)]
    private static extern void umbrix_free_string(IntPtr ptr);

    static void Main()
    {
        string code = "def n = 7\nsay \"Hola desde C# llamando a Umbrix! 7*6 = {n * 6}\"";
        IntPtr ptr = umbrix_eval_c(code);
        try
        {
            string result = Marshal.PtrToStringUTF8(ptr) ?? "";
            Console.WriteLine(result);
        }
        finally
        {
            umbrix_free_string(ptr);
        }
    }
}
