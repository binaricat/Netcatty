try {
    $global:__ncPipe = [IO.Pipes.NamedPipeClientStream]::new('.', 'PIPE_ID', [IO.Pipes.PipeDirection]::InOut, [IO.Pipes.PipeOptions]::Asynchronous)
    $global:__ncPipe.Connect(500)
    $global:__ncVersion = 0
    $global:__ncPrompt = $function:prompt
    function global:prompt {
        $text = & $global:__ncPrompt
        if ($global:__ncPipe) {
            try {
                $p = $global:__ncPipe
                $global:__ncVersion++
                $p.Write([BitConverter]::GetBytes([long]$global:__ncVersion), 0, 8)
                $ack = [byte[]]::new(1)
                $read = $p.ReadAsync($ack, 0, 1)
                if (!$read.Wait(500) -or $read.Result -ne 1 -or $ack[0] -ne 1) { throw 'No acknowledgement' }
                $path = if ($PWD.Provider.Name -eq 'FileSystem') { $PWD.ProviderPath } else { '' }
                $data = [Text.Encoding]::UTF8.GetBytes([string]$path)
                $p.Write([BitConverter]::GetBytes([int]$data.Length), 0, 4)
                if ($data.Length) { $p.Write($data, 0, $data.Length) }
            } catch {
                $global:__ncPipe.Dispose()
                $global:__ncPipe = $null
            }
        }
        $text
    }
} catch {
    if ($global:__ncPipe) { $global:__ncPipe.Dispose() }
}
