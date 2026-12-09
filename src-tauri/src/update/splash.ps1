$ErrorActionPreference = 'SilentlyContinue'
Add-Type -AssemblyName PresentationFramework,PresentationCore,WindowsBase

# The progress window while the app updates: the Glass + Dial instrument
# (07b §10) in miniature. The ring turns while it works; with Windows'
# animation effects off it stands still.
$stageFile    = '__STAGE_FILE__'
$versionBadge = '__VERSION_BADGE__'
$allowMotion  = $true
try { $allowMotion = [bool][System.Windows.SystemParameters]::ClientAreaAnimation } catch {}

$copy = @{
    closing     = 'Closing the app'
    installing  = 'Installing the update'
    relaunching = 'Starting again'
    failed      = "The update couldn't be installed. The current version starts again."
    done        = 'Starting again'
}

$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Width="320" Height="320"
        WindowStyle="None" ResizeMode="NoResize"
        AllowsTransparency="True" Background="Transparent"
        Topmost="True" ShowInTaskbar="False"
        WindowStartupLocation="CenterScreen"
        UseLayoutRounding="True" SnapsToDevicePixels="True"
        TextOptions.TextFormattingMode="Ideal">
  <Border x:Name="Card" Margin="16" CornerRadius="28" BorderThickness="1"
          Background="#F20E0E11" BorderBrush="#14FFFFFF" Opacity="0">
    <Grid Margin="24,32,24,22">
      <Grid.RowDefinitions>
        <RowDefinition Height="*"/>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="Auto"/>
        <RowDefinition Height="Auto"/>
      </Grid.RowDefinitions>

      <Grid Grid.Row="0" Width="104" Height="104" HorizontalAlignment="Center" VerticalAlignment="Center">
        <Ellipse Stroke="#21FFFFFF" StrokeThickness="3"/>
        <Ellipse x:Name="Arc" Stroke="#FF6A2B" StrokeThickness="3"
                 StrokeDashArray="9 100" StrokeDashCap="Round" RenderTransformOrigin="0.5,0.5">
          <Ellipse.RenderTransform>
            <RotateTransform x:Name="ArcTurn" Angle="-90"/>
          </Ellipse.RenderTransform>
        </Ellipse>
        <Viewbox Width="34" Height="34">
          <Canvas Width="20" Height="20">
            <Path Data="M2.4 13.3 L10 17.8 L17.6 13.3" Stroke="#F5F5F6" StrokeThickness="1.6"
                  StrokeStartLineCap="Round" StrokeEndLineCap="Round" StrokeLineJoin="Round" Opacity="0.35"/>
            <Path Data="M2.4 9.9 L10 14.4 L17.6 9.9" Stroke="#F5F5F6" StrokeThickness="1.6"
                  StrokeStartLineCap="Round" StrokeEndLineCap="Round" StrokeLineJoin="Round" Opacity="0.6"/>
            <Path Data="M10 2 L17.6 6.5 L10 11 L2.4 6.5 Z" Fill="#FF6A2B" Stroke="#FF6A2B"
                  StrokeThickness="1" StrokeLineJoin="Round"/>
          </Canvas>
        </Viewbox>
      </Grid>

      <TextBlock Grid.Row="1" Margin="0,22,0,0" Text="Updating OSSI Optimizer"
                 FontFamily="Segoe UI Variable Display, Segoe UI" FontSize="16" FontWeight="SemiBold"
                 Foreground="#F5F5F6" HorizontalAlignment="Center"/>
      <TextBlock x:Name="StageText" Grid.Row="2" Margin="0,6,0,0" MinHeight="34"
                 FontFamily="Segoe UI Variable Text, Segoe UI" FontSize="12.5" Foreground="#99FFFFFF"
                 TextAlignment="Center" TextWrapping="Wrap" HorizontalAlignment="Center"/>
      <TextBlock x:Name="Badge" Grid.Row="3" Margin="0,8,0,0"
                 FontFamily="Cascadia Mono, Consolas" FontSize="11" Foreground="#75FFFFFF"
                 HorizontalAlignment="Center"/>
    </Grid>
  </Border>
</Window>
'@

$window = [System.Windows.Markup.XamlReader]::Parse($xaml)
if (-not $window) { exit 0 }
$card  = $window.FindName('Card')
$arc   = $window.FindName('Arc')
$turn  = $window.FindName('ArcTurn')
$stage = $window.FindName('StageText')
$badge = $window.FindName('Badge')
$badge.Text = $versionBadge
$stage.Text = $copy['closing']

$ember = [System.Windows.Media.ColorConverter]::ConvertFromString('#FF6A2B')
$red   = [System.Windows.Media.ColorConverter]::ConvertFromString('#FF8C9A')

$window.Add_ContentRendered({
    if ($allowMotion) {
        $fade = New-Object System.Windows.Media.Animation.DoubleAnimation(0, 1, [TimeSpan]::FromMilliseconds(220))
        $card.BeginAnimation([System.Windows.UIElement]::OpacityProperty, $fade)
        $spin = New-Object System.Windows.Media.Animation.DoubleAnimation(-90, 270, [TimeSpan]::FromMilliseconds(1400))
        $spin.RepeatBehavior = [System.Windows.Media.Animation.RepeatBehavior]::Forever
        $turn.BeginAnimation([System.Windows.Media.RotateTransform]::AngleProperty, $spin)
    } else {
        $card.Opacity = 1
    }
})

$started = Get-Date
$timer = New-Object System.Windows.Threading.DispatcherTimer
$timer.Interval = [TimeSpan]::FromMilliseconds(180)
$timer.Add_Tick({
    # A safety net: the window never outlives the update by much.
    if (((Get-Date) - $started).TotalMinutes -gt 3) { $window.Close(); return }
    $name = 'closing'
    try { $name = ([System.IO.File]::ReadAllText($stageFile)).Trim() } catch { $name = 'done' }
    if ($name -eq 'done') { $window.Close(); return }
    if ($copy.ContainsKey($name)) { $stage.Text = $copy[$name] }
    if ($name -eq 'failed') {
        $arc.Stroke = New-Object System.Windows.Media.SolidColorBrush($red)
        $stage.Foreground = New-Object System.Windows.Media.SolidColorBrush($red)
    } else {
        $arc.Stroke = New-Object System.Windows.Media.SolidColorBrush($ember)
    }
})
$timer.Start()
$null = $window.ShowDialog()
