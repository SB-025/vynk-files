param($folder, $iso)
$i = New-Object -ComObject IMAPI2FS.MsftFileSystemImage
$i.FileSystemsToCreate = 4; $i.VolumeName = 'VYNKTEST'
$i.Root.AddTree($folder, $false)
$s = $i.CreateResultImage().ImageStream
Add-Type -TypeDefinition 'using System;using System.IO;using System.Runtime.InteropServices.ComTypes;public class W{public static void Go(object o,string p){var s=(IStream)o;var b=new byte[1<<16];var n=System.Runtime.InteropServices.Marshal.AllocHGlobal(4);using(var f=File.Create(p)){while(true){s.Read(b,b.Length,n);int r=System.Runtime.InteropServices.Marshal.ReadInt32(n);if(r==0)break;f.Write(b,0,r);}}}}'
[W]::Go($s, $iso)
