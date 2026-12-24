# Instala a última versão do devtator no Windows.
#   irm https://raw.githubusercontent.com/mateusgomst/devtator/main/install.ps1 | iex
#
# Põe o programa em %LOCALAPPDATA%\Programs\devtator e essa pasta no PATH do usuário. Não pede administrador.

# tudo num bloco: se o download deste script cair no meio, nada roda pela metade
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue' # a barra deixa o download muito mais lento
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 'Tls12'

    $url = if ($env:DEVTATOR_URL) { $env:DEVTATOR_URL } else { 'https://github.com/mateusgomst/devtator/releases/latest/download' }
    $file = 'devtator-windows-x86_64.zip'
    $bin = Join-Path $env:LOCALAPPDATA 'Programs\devtator'
    $tmp = Join-Path ([IO.Path]::GetTempPath()) "devtator-$([Guid]::NewGuid())"

    if (-not [Environment]::Is64BitOperatingSystem) { throw 'devtator: só há versão para Windows de 64 bits' }
    if ([Environment]::OSVersion.Version.Build -lt 17763) { throw 'devtator: precisa do Windows 10 1809 ou mais novo' }

    New-Item -ItemType Directory -Force $tmp, $bin | Out-Null
    try {
        foreach ($name in $file, 'SHA256SUMS') {
            try { Invoke-WebRequest -UseBasicParsing "$url/$name" -OutFile (Join-Path $tmp $name) }
            catch { throw "devtator: não consegui baixar $url/$name" }
        }
        # confere com o SHA256SUMS da mesma versão
        $line = Get-Content (Join-Path $tmp 'SHA256SUMS') | Where-Object { $_ -like "*  $file" }
        if (-not $line) { throw "devtator: $file não está no SHA256SUMS" }
        if ((Get-FileHash (Join-Path $tmp $file) -Algorithm SHA256).Hash -ne ($line -split ' ')[0]) {
            throw 'devtator: o arquivo baixado não confere com o SHA-256'
        }
        Expand-Archive (Join-Path $tmp $file) $tmp -Force

        # copia antes de mexer no que já está instalado: se falhar, o de antes continua lá
        $new = Join-Path $bin "devtator.$([Guid]::NewGuid()).new"
        Copy-Item (Join-Path $tmp 'devtator.exe') $new

        # o Windows não deixa trocar um programa aberto, mas deixa mudar o nome dele
        foreach ($name in 'devtator.exe', 'dev.exe') {
            $to = Join-Path $bin $name
            if (Test-Path $to) { Move-Item $to "$to.$([Guid]::NewGuid()).old" }
        }
        Move-Item $new (Join-Path $bin 'devtator.exe')
        # `dev` é o mesmo arquivo com outro nome. Só se nenhum outro programa já se chama assim
        $other = Get-Command dev -ErrorAction SilentlyContinue
        if (-not $other) {
            New-Item -ItemType HardLink -Path (Join-Path $bin 'dev.exe') -Target (Join-Path $bin 'devtator.exe') | Out-Null
        }
        Remove-Item (Join-Path $bin '*.old') -ErrorAction SilentlyContinue
    } finally {
        Remove-Item $tmp, (Join-Path $bin '*.new') -Recurse -Force -ErrorAction SilentlyContinue
    }

    # a pasta pode já estar lá com um %NOME% ou com uma barra no fim
    $has = { param($list) ($list -split ';' | ForEach-Object { [Environment]::ExpandEnvironmentVariables($_).TrimEnd('\') }) -contains $bin }
    # direto no registro: o [Environment] trocaria os %NOMES% do PATH pelos valores deles
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    if (-not (& $has $path)) {
        $key.SetValue('Path', (@($path.TrimEnd(';'), $bin) | Where-Object { $_ }) -join ';', 'ExpandString')
        # mudar uma variável qualquer faz o Windows avisar os programas abertos
        [Environment]::SetEnvironmentVariable('devtator_path', '1', 'User')
        [Environment]::SetEnvironmentVariable('devtator_path', $null, 'User')
    }
    $key.Close()
    if (-not (& $has $env:Path)) { $env:Path = "$($env:Path.TrimEnd(';'));$bin" }

    if ($other) {
        $owner = if ($other.Source) { $other.Source } else { 'um alias ou função do seu PowerShell' }
        Write-Host "Pronto. Abra com: devtator (o nome dev já é de $owner)"
    }
    else { Write-Host 'Pronto. Abra com: dev' }
}
