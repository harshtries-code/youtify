//! Asynchronous WebView2 startup. Both completions run on the window STA.
//! No nested message pump in the frame loop, even on a cold profile.
use super::{Events, Presentation, allowed};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, path::Path, rc::Rc};
use webview2_com::{
    CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    DownloadStartingEventHandler, HistoryChangedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
        CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_4, ICoreWebView2_19,
        ICoreWebView2Controller, ICoreWebView2Controller2,
    },
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND, RECT},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SW_HIDE, SW_SHOWNA, SWP_NOACTIVATE, SWP_NOZORDER,
            SetWindowPos, ShowWindow, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
        },
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result, w},
};

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx on this same GUI thread.
        unsafe { CoUninitialize() };
    }
}

struct Container {
    hwnd: HWND,
    _apartment: Apartment,
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: only destroy the private container, never the eframe parent.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub(super) struct Startup {
    container: Rc<Container>,
    result: Rc<Cell<Option<Result<ICoreWebView2Controller>>>>,
}

impl Startup {
    pub(super) fn start(frame: &eframe::Frame, data: &Path, ctx: &egui::Context) -> Result<Self> {
        let RawWindowHandle::Win32(handle) = frame
            .window_handle()
            .map_err(|_| windows::core::Error::from(E_FAIL))?
            .as_raw()
        else {
            return Err(E_FAIL.into());
        };
        let parent = HWND(handle.hwnd.get() as *mut _);
        let data = HSTRING::from(data.as_os_str());
        // SAFETY: the view and callbacks never leave this thread. The child
        // is created hidden and cannot take focus or appear as another app.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let apartment = Apartment;
            let hwnd = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                None,
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                0,
                0,
                1,
                1,
                Some(parent),
                None,
                None,
                None,
            )?;
            let container = Rc::new(Container {
                hwnd,
                _apartment: apartment,
            });
            let result = Rc::new(Cell::new(None));
            let weak = Rc::downgrade(&result);
            let wake = ctx.clone();
            let window = container.clone();
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &data,
                None,
                &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                    move |status, env| {
                        let Some(slot) = weak.upgrade() else {
                            return Ok(());
                        };
                        let repaint = wake.clone();
                        let create = status
                            .and_then(|_| env.ok_or_else(|| windows::core::Error::from(E_FAIL)))
                            .and_then(|env| {
                                env.CreateCoreWebView2Controller(
                                    window.hwnd,
                                    &CreateCoreWebView2ControllerCompletedHandler::create(
                                        Box::new(move |status, ctrl| {
                                            let _keep_alive = window;
                                            if let Some(slot) = weak.upgrade() {
                                                if let Some(c) = ctrl.as_ref() {
                                                    let _ = c.SetIsVisible(false);
                                                }
                                                slot.set(Some(status.and_then(|_| {
                                                    ctrl.ok_or_else(|| {
                                                        windows::core::Error::from(E_FAIL)
                                                    })
                                                })));
                                                repaint.request_repaint();
                                            } else if let Some(c) = ctrl {
                                                let _ = c.Close();
                                            }
                                            Ok(())
                                        }),
                                    ),
                                )
                            });
                        if let Err(e) = create {
                            slot.set(Some(Err(e)));
                            wake.request_repaint();
                        }
                        Ok(())
                    },
                )),
            )?;
            Ok(Self { container, result })
        }
    }

    pub(super) fn ready(&self) -> Option<Result<View>> {
        self.result.take().map(|result| {
            let controller = result?;
            // SAFETY: the completed controller belongs to the live container.
            let core = unsafe { controller.CoreWebView2()? };
            Ok(View {
                core,
                controller,
                container: self.container.clone(),
            })
        })
    }
}

impl Drop for Startup {
    fn drop(&mut self) {
        if let Some(Ok(ctrl)) = self.result.take() {
            // SAFETY: a completed controller may still be pending first paint.
            unsafe {
                let _ = ctrl.Close();
            }
        }
    }
}

pub(super) struct View {
    pub(super) core: ICoreWebView2,
    controller: ICoreWebView2Controller,
    container: Rc<Container>,
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: detach event sources before releasing the owned HWND.
        unsafe {
            let _ = self.controller.Close();
        }
    }
}

/// Install once per top-level document. No input or page data crosses the
/// WebView boundary. The script leaves sign-in documents untouched.
pub(super) fn install_scroll(core: &ICoreWebView2) {
    let script = HSTRING::from(include_str!("scroll.js"));
    let done = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(|status, value| {
        if status.is_ok() && value == "true" {
            log::debug!("Spotify direct scroll enabled");
        }
        Ok(())
    }));
    // SAFETY: called from the controller's DOMContentLoaded event on its STA.
    if unsafe { core.ExecuteScript(&script, &done) }.is_err() {
        log::debug!("Spotify direct scroll unavailable for this document");
    }
}

impl View {
    pub(super) fn check_content(&self, events: &Rc<Events>, ctx: &egui::Context) -> Result<()> {
        use std::time::{Duration, Instant};
        use webview2_com::ExecuteScriptCompletedHandler;
        let events = events.clone();
        let navigation = events.navigation.get();
        let ctx = ctx.clone();
        // SAFETY: the result is a presentation state only. No text,
        // account details, URLs or media are copied out of the child.
        unsafe {
            self.core.ExecuteScript(
                w!("(() => {
                    if (location.origin !== 'https://open.spotify.com' && location.href !== 'about:blank' && location.protocol !== 'data:') {
                        const account = location.origin === 'https://accounts.spotify.com' || location.origin === 'https://www.spotify.com';
                        return account && document.readyState !== 'loading' ? 2 : 0;
                    }
                    const visible = el => {
                        const r = el.getBoundingClientRect();
                        return r.width && r.height && r.bottom > 0 && r.top < innerHeight &&
                            r.right > 0 && r.left < innerWidth &&
                            (!el.checkVisibility || el.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})) &&
                            (el.tagName !== 'IMG' || el.naturalWidth);
                    };
                    const any = selector => Array.from(document.querySelectorAll(selector)).some(visible);
                    const main = selector => any(':is(main,[role=main]) :is(' + selector + ')');
                    if (any('[role=dialog],[role=alert]') || main('h1,h2,[role=heading],img')) return 2;
                    // Empty shelves already have carousel arrows and navigation
                    // links. Only actual content or a usable form can replace
                    // the placeholder when the first document is slow.
                    if (main('a[href*=\"/track/\"],a[href*=\"/album/\"],a[href*=\"/playlist/\"],a[href*=\"/episode/\"]')) return 2;
                    return main('form input[type=email],form input[type=password],form input[type=tel],form input[autocomplete=username]') ? 1 : 0;
                })()"),
                &ExecuteScriptCompletedHandler::create(Box::new(move |result,value| {
                    events.checking.set(false);
                    if events.navigation.get() != navigation {
                        ctx.request_repaint();
                        return Ok(());
                    }
                    events.content_ready.set(result.is_ok() && value == "2");
                    events.controls_ready.set(result.is_ok() && value == "1");
                    events.next_check.set(Some(Instant::now()+Duration::from_millis(200)));
                    ctx.request_repaint();
                    Ok(())
                }))
            )
        }
    }

    /// egui's screenshots omit child HWNDs. Capture the browser surface
    /// only in a scripted, muted, disposable test profile.
    pub(super) fn capture(&self, path: &Path) -> Result<()> {
        use webview2_com::{
            CapturePreviewCompletedHandler,
            Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
        };
        use windows::Win32::{
            System::Com::{STGM_CREATE, STGM_SHARE_EXCLUSIVE, STGM_WRITE},
            UI::Shell::SHCreateStreamOnFileEx,
        };
        // SAFETY: WebView2 retains the stream during asynchronous capture.
        unsafe {
            let mode = (STGM_CREATE | STGM_WRITE | STGM_SHARE_EXCLUSIVE).0;
            let stream =
                SHCreateStreamOnFileEx(&HSTRING::from(path.as_os_str()), mode, 0, true, None)?;
            self.core.CapturePreview(
                COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                &stream,
                &CapturePreviewCompletedHandler::create(Box::new(|result| {
                    log::info!("Spotify capture succeeded={}", result.is_ok());
                    Ok(())
                })),
            )
        }
    }

    pub(super) fn hwnd(&self) -> HWND {
        self.container.hwnd
    }

    pub(super) fn configure(&self, events: &Rc<Events>, ctx: &egui::Context) -> Result<()> {
        let (nav, repaint) = (events.clone(), ctx.clone());
        let layout_test = super::super::dev::isolated_fixture("YTM_TEST_WEB_LAYOUT");
        let (popup, wake) = (events.clone(), ctx.clone());
        let (history, redraw) = (events.clone(), ctx.clone());
        // SAFETY: event objects own the captured cells. The view is closed
        // before its parent is released and there is no web-to-native bridge.
        unsafe {
            let settings = self.core.Settings()?;
            settings.SetAreDevToolsEnabled(false)?;
            settings.SetIsStatusBarEnabled(false)?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            self.controller
                .cast::<ICoreWebView2Controller2>()?
                .SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                    A: 255,
                    R: 18,
                    G: 18,
                    B: 18,
                })?;
            let mut token = 0;
            self.core.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let mut uri = PWSTR::null();
                        args.Uri(&mut uri)?;
                        let uri = take_pwstr(uri);
                        // A disposable layout test can only display the built-in
                        // document. Normal windows keep the Spotify-only policy.
                        let permit = if layout_test {
                            // NavigateToString can report a data URI before
                            // committing the document as about:blank.
                            let blank = uri == "about:blank";
                            let html = uri.starts_with("data:text/html");
                            log::debug!("layout test navigation blank={blank} inline={html}");
                            blank || html
                        } else {
                            allowed(&uri)
                        };
                        if permit {
                            nav.navigation.set(nav.navigation.get().wrapping_add(1));
                            nav.next_check.set(None);
                            nav.metadata.replace(None);
                            nav.document_ready.set(false);
                            nav.receiving.set(false);
                            nav.content_ready.set(false);
                            nav.controls_ready.set(false);
                            nav.loading.set(true);
                        } else {
                            nav.blocked.set(true);
                            args.SetCancel(true)?;
                        }
                        repaint.request_repaint();
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            self.core.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |sender, _| {
                    if let Some(sender) = sender {
                        let (mut back, mut forward) = (BOOL::default(), BOOL::default());
                        sender.CanGoBack(&mut back)?;
                        sender.CanGoForward(&mut forward)?;
                        history.history.set((back.as_bool(), forward.as_bool()));
                        redraw.request_repaint();
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            self.core.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        args.SetHandled(true)?;
                    }
                    popup.blocked.set(true);
                    wake.request_repaint();
                    Ok(())
                })),
                &mut token,
            )?;
            self.core.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }

    pub(super) fn set_presentation(&self, state: Presentation) -> Result<()> {
        // The child HWND stays hidden during preparation, so no browser
        // pixels or pointer events can cover the loading UI or transition.
        // SAFETY: both objects are owned for the duration of the call.
        unsafe {
            self.controller
                .SetIsVisible(state != Presentation::Hidden)?;
            let _ = ShowWindow(
                self.hwnd(),
                if state == Presentation::Shown {
                    SW_SHOWNA
                } else {
                    SW_HIDE
                },
            );
        }
        Ok(())
    }

    pub(super) fn low_memory(&self, low: bool) {
        // SAFETY: optimization supported by newer runtimes only.
        unsafe {
            if let Ok(v) = self.core.cast::<ICoreWebView2_19>() {
                let _ = v.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL(
                    i32::from(low),
                ));
            }
        }
    }

    pub(super) fn resize(&self, r: wry::Rect, zoom: f64) -> Result<()> {
        let pos = r.position.to_physical::<i32>(1.);
        let size = r.size.to_physical::<i32>(1.);
        let rect = RECT {
            left: 0,
            top: 0,
            right: size.width,
            bottom: size.height,
        };
        // SAFETY: coordinates are physical pixels relative to this parent.
        unsafe {
            SetWindowPos(
                self.hwnd(),
                None,
                pos.x,
                pos.y,
                size.width,
                size.height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
            self.controller.SetBoundsAndZoomFactor(rect, zoom)
        }
    }

    pub(super) fn load_url(&self, url: &str) -> Result<()> {
        if super::super::dev::isolated_fixture("YTM_TEST_WEB_LAYOUT") {
            log::info!("Opening the isolated browser layout test");
            let page = HSTRING::from(include_str!("../../testdata/web-layout.html"));
            // SAFETY: this static test document is copied by the controller.
            return unsafe { self.core.NavigateToString(&page) };
        }
        // SAFETY: WebView2 copies the string for navigation.
        unsafe { self.core.Navigate(&HSTRING::from(url)) }
    }

    pub(super) fn step(&self, forward: bool) {
        // SAFETY: history actions only touch this controller.
        unsafe {
            let _ = if forward {
                self.core.GoForward()
            } else {
                self.core.GoBack()
            };
        }
    }

    pub(super) fn reload(&self) -> Result<()> {
        // SAFETY: reload only touches this controller.
        unsafe { self.core.Reload() }
    }

    pub(super) fn read_track(&self, events: &Rc<Events>, ctx: &egui::Context) {
        if events.reading_track.replace(true) {
            return;
        }
        let state = events.clone();
        let wake = ctx.clone();
        // SAFETY: a static script on the WebView's STA. Only the two bounded
        // Media Session display fields leave the player. Never persist or log them.
        let result = unsafe {
            self.core.ExecuteScript(
                w!("(() => {if (location.origin !== 'https://open.spotify.com') return null; const m = navigator.mediaSession?.metadata; return m?.title ? [m.title.slice(0,180), (m.artist || '').slice(0,120)] : null;})()"),
                &webview2_com::ExecuteScriptCompletedHandler::create(Box::new(move |result, value| {
                    state.reading_track.set(false);
                    let track = result.ok().and_then(|_| serde_json::from_str::<[String;2]>(&value).ok())
                        .filter(|[title, _]| !title.trim().is_empty());
                    if *state.metadata.borrow() != track {
                        state.metadata.replace(track);
                        wake.request_repaint();
                    }
                    Ok(())
                }))
            )
        };
        if result.is_err() {
            events.reading_track.set(false);
        }
    }

    pub(super) fn transport(
        &self,
        events: &Rc<Events>,
        ctx: &egui::Context,
        action: super::Transport,
    ) {
        use super::Transport::*;
        let key = match action {
            Toggle => "playpause",
            Next => "skip-forward",
            Previous => "skip-back",
        };
        // Ask the visible site's own controls. Unavailable controls stay unavailable.
        let script = format!(
            "(() => {{ if(location.origin !== 'https://open.spotify.com') return false; const b = document.querySelector('button[data-testid=control-button-{key}]'); if(!b || b.disabled || b.getAttribute('aria-disabled') === 'true') return false; b.click(); return true; }})()"
        );
        let state = events.clone();
        let wake = ctx.clone();
        // SAFETY: the string contains only the fixed enum above. WebView2 copies
        // it during the call. The callback owns no borrowed host references.
        let result = unsafe {
            self.core.ExecuteScript(
                &windows::core::HSTRING::from(script),
                &webview2_com::ExecuteScriptCompletedHandler::create(Box::new(
                    move |result, value| {
                        if result.is_err() || value != "true" {
                            state.transport_failed.set(true);
                        }
                        wake.request_repaint();
                        Ok(())
                    },
                )),
            )
        };
        if result.is_err() {
            events.transport_failed.set(true);
            ctx.request_repaint();
        }
    }

    pub(super) fn pause_media(&self) {
        // SAFETY: static, origin-guarded transport action with no return data.
        unsafe {
            let _ = self.core.ExecuteScript(w!("if (location.origin === 'https://open.spotify.com') { const b = document.querySelector('button[data-testid=control-button-playpause]'); if (b && !b.disabled && navigator.mediaSession?.playbackState === 'playing') b.click(); else document.querySelectorAll('audio,video').forEach(m => m.pause()); }"), None);
        }
    }
}
