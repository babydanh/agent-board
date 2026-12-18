// Windows stand-in for a fake program. The board starts programs by bare name
// without a shell, and Windows then finds only .exe/.com files, so each fake is
// a copy of this tiny exe named after the program (cua-driver.exe, reg.exe, ...).
// It runs CONTRACT_FAKES_NODE on CONTRACT_FAKES_DIR\<own name>.cjs with the
// rest of its own command line passed through verbatim, and exits with the
// script's exit code.
using System;
using System.Diagnostics;
using System.IO;

static class FakeShim {
  static int Main() {
    string name = Path.GetFileNameWithoutExtension(Process.GetCurrentProcess().MainModule.FileName);
    string dir = Environment.GetEnvironmentVariable("CONTRACT_FAKES_DIR");
    string node = Environment.GetEnvironmentVariable("CONTRACT_FAKES_NODE");
    if (dir == null || node == null) {
      Console.Error.WriteLine("contract fake " + name + ": CONTRACT_FAKES_DIR or CONTRACT_FAKES_NODE is not set");
      return 127;
    }
    // Skip argv[0] the way the C runtime parses it: quoted, or up to the first blank.
    string line = Environment.CommandLine;
    int i = 0;
    if (line.Length > 0 && line[0] == '"') {
      i = line.IndexOf('"', 1);
      i = i < 0 ? line.Length : i + 1;
    } else {
      while (i < line.Length && line[i] != ' ' && line[i] != '\t') i++;
    }
    string rest = line.Substring(i).TrimStart(' ', '\t');
    string script = "\"" + Path.Combine(dir, name + ".cjs") + "\"";
    var info = new ProcessStartInfo(node, script + " " + rest) { UseShellExecute = false };
    using (Process child = Process.Start(info)) {
      child.WaitForExit();
      return child.ExitCode;
    }
  }
}
