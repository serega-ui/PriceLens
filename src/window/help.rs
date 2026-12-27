use super::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus;

pub(super) const CARD: i32 = 89;
const OFFSET: i32 = 100;
pub(super) fn is_button(id: i32) -> bool {
    (OFFSET..2 * OFFSET).contains(&id)
}
pub(super) fn button(field: i32) -> i32 {
    field + OFFSET
}

pub(super) fn topics() -> impl Iterator<Item = (i32, &'static str)> {
    [
        (STARTUP,"Запускать PriceLens при входе в Windows, чтобы распознавание было доступно без ручного запуска. По умолчанию включено."),
        (DELAY,"Время наведения на цену до распознавания. Увеличьте задержку, чтобы избежать случайных срабатываний. По умолчанию 300 мс."),
        (WINDOW_THEME,"Меняет только окно настроек. Системная тема следует за Windows. По умолчанию тёмная."),
        (RECOGNITION,"Приостановите распознавание цен в Steam без выхода из PriceLens. При запуске распознавание включено."),
        (FONT,"Размер текста подсказки в Steam. Крупный текст занимает больше места. По умолчанию 15."),
        (THEME,"Меняет фон и текст подсказки в Steam независимо от окна настроек. По умолчанию тёмная."),
        (TRANSPARENCY,"Чем выше прозрачность, тем лучше видна игра за подсказкой. По умолчанию 6 %."),
        (POSITION,"Выберите сторону от указателя, чтобы подсказка не закрывала цену. По умолчанию снизу справа."),
        (PRECISION,"Количество знаков после запятой при показе сумм. По умолчанию 2. На курс не влияет."),
        (SAVINGS,"Показывать разницу между ценой до скидки и ценой со скидкой. По умолчанию включено."),
    ].into_iter().chain(PAIRS.map(|(check,_,_,_)|(check,"Ручной курс заменяет официальный для этой пары до снятия галочки. По умолчанию используется официальный курс.")))
    .chain(shortcuts::rows().zip([
        "Приостанавливает или возобновляет распознавание цен без выхода из игры. По умолчанию Ctrl+Alt+C.",
        "Открывает настройки поверх текущего приложения без поиска значка в трее. По умолчанию Ctrl+Alt+S.",
        "Запрашивает свежие официальные курсы. Ручные курсы сохраняются. По умолчанию Ctrl+Alt+R.",
        "Включает или выключает диагностику распознавания. При выключении данные очищаются. По умолчанию Ctrl+Alt+D.",
    ]).map(|(row,text)|(row.key,text)))
}

pub(super) fn dismiss(window: HWND) {
    unsafe {
        ShowWindow(GetDlgItem(window, CARD), SW_HIDE);
    }
}

pub(super) fn show(child: HWND) {
    unsafe {
        let window = GetParent(child);
        let Some((_, text)) = topics().find(|(field, _)| button(*field) == GetDlgCtrlID(child))
        else {
            return;
        };
        if IsWindowVisible(child) == 0 || IsIconic(window) != 0 {
            return;
        }
        if GetFocus() == child {
            reveal_focus(window);
        }
        let card = GetDlgItem(window, CARD);
        let mut r = std::mem::zeroed();
        GetWindowRect(child, &mut r);
        MapWindowPoints(null_mut(), window, (&mut r as *mut RECT).cast(), 2);
        let mut area = std::mem::zeroed();
        GetClientRect(window, &mut area);
        let scale = layout::scale(window);
        let px = |v: i32| v * scale / 96;
        let width = px(320).min(area.right - px(32));
        let height = px(112);
        let x = r.left.min(area.right - width - px(8)).max(0);
        let y = if r.bottom + px(8) + height <= layout::workspace(window).0.bottom {
            r.bottom + px(8)
        } else {
            (r.top - px(8) - height).max(0)
        };
        appearance::card(window);
        set_text(window, CARD, text);
        SetWindowPos(
            card,
            HWND_TOP,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        SetWindowLongPtrW(card, GWLP_USERDATA, child as isize);
    }
}

pub(super) fn open_for(window: HWND, child: HWND) -> bool {
    unsafe {
        let card = GetDlgItem(window, CARD);
        !child.is_null()
            && IsWindowVisible(card) != 0
            && GetWindowLongPtrW(card, GWLP_USERDATA) == child as isize
    }
}

pub(super) fn leave(child: HWND) {
    unsafe {
        let window = GetParent(child);
        if open_for(window, child) {
            dismiss(window);
        }
    }
}
