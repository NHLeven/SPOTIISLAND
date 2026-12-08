using System.Threading;
using System.Windows;
using SpotiIsland.App.Native;
using SpotiIsland.App.Services;
using SpotiIsland.App.ViewModels;

namespace SpotiIsland.App;

public partial class App : Application
{
    private Mutex? _singleInstanceMutex;
    private IslandViewModel? _viewModel;
    private TrayIconHost? _trayIconHost;
    private MainWindow? _mainWindow;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);

        _singleInstanceMutex = new Mutex(initiallyOwned: true, "SpotiIsland_SingleInstance_Mutex", out var isNewInstance);
        if (!isNewInstance)
        {
            Shutdown();
            return;
        }

        var settingsService = new SettingsService();
        var startupService = new StartupRegistryService();

        _viewModel = new IslandViewModel(settingsService, startupService);
        _mainWindow = new MainWindow(_viewModel);
        MainWindow = _mainWindow;

        _trayIconHost = new TrayIconHost
        {
            IsTranslationEnabled = () => _viewModel.IsTranslationEnabled,
            IsHideWhenSpotifyVisibleEnabled = () => _viewModel.HideWhenSpotifyVisible,
            IsHideInFullscreenEnabled = () => _viewModel.HideInFullscreen,
            IsAutoCollapseEnabled = () => _viewModel.AutoCollapseOnDeactivate,
            IsStartupEnabled = () => _viewModel.IsStartupEnabled
        };

        _trayIconHost.ToggleExpandRequested += () => _mainWindow.Dispatcher.Invoke(() => _mainWindow.ToggleExpanded());
        _trayIconHost.OpenSpotifyRequested += () => _mainWindow.Dispatcher.Invoke(() => _mainWindow.LaunchSpotifyWithMorph());
        _trayIconHost.SnapTopCenterRequested += () => _mainWindow.Dispatcher.Invoke(() => _mainWindow.SnapToTopCenter(saveClear: true));
        _trayIconHost.RepairBridgeRequested += () => _ = _viewModel.RepairSpicetifyBridgeAsync();
        _trayIconHost.ToggleTranslationRequested += () => _mainWindow.Dispatcher.Invoke(() => _viewModel.IsTranslationEnabled = !_viewModel.IsTranslationEnabled);
        _trayIconHost.ToggleHideWhenSpotifyVisibleRequested += () => _mainWindow.Dispatcher.Invoke(() => _viewModel.HideWhenSpotifyVisible = !_viewModel.HideWhenSpotifyVisible);
        _trayIconHost.ToggleHideInFullscreenRequested += () => _mainWindow.Dispatcher.Invoke(() => _viewModel.HideInFullscreen = !_viewModel.HideInFullscreen);
        _trayIconHost.ToggleAutoCollapseRequested += () => _mainWindow.Dispatcher.Invoke(() => _viewModel.AutoCollapseOnDeactivate = !_viewModel.AutoCollapseOnDeactivate);
        _trayIconHost.ToggleStartupRequested += () => _mainWindow.Dispatcher.Invoke(() => _viewModel.ToggleStartup());
        _trayIconHost.ExitRequested += () => Dispatcher.Invoke(() => Shutdown());

        _viewModel.TrayMetadataChanged += () =>
        {
            var tip = _viewModel.HasTrack
                ? $"SpotiIsland · {_viewModel.Title} - {_viewModel.Artist}"
                : (_viewModel.IsConnected ? "SpotiIsland · Đã kết nối Spotify" : "SpotiIsland · Đang chờ Spotify");
            _trayIconHost.UpdateTooltip(tip);
        };

        _viewModel.Start();
        _mainWindow.Show();
    }

    protected override async void OnExit(ExitEventArgs e)
    {
        _trayIconHost?.Dispose();
        if (_viewModel is not null)
        {
            await _viewModel.DisposeAsync();
        }
        _singleInstanceMutex?.ReleaseMutex();
        _singleInstanceMutex?.Dispose();
        base.OnExit(e);
    }
}
