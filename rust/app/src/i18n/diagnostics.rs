//! Translate application diagnostics at display time, including errors in older recordings.
//! Text supplied by the OS or provider is retained for troubleshooting.
use super::{Language, overlay_errors, party_errors};

pub fn diagnostic(language: Language, message: &str) -> String {
    if language == Language::English {
        return message.to_owned();
    }
    let (summary, detail) = message.split_once(": ").unwrap_or((message, ""));
    if let Some(translated) = party_errors::russian(summary) {
        return if detail.is_empty() {
            translated.to_owned()
        } else {
            format!("{translated}: {detail}")
        };
    }
    if let Some(text) = static_message(message) {
        return text.into();
    }
    if let Some((binary, detail)) = message
        .strip_prefix("Cannot start ")
        .and_then(|s| s.split_once(". Install the CLI, sign in and verify the executable path."))
    {
        return format!(
            "Не удалось запустить {binary}. Установите CLI, войдите в аккаунт и проверьте путь к программе.{detail}"
        );
    }
    const PATTERNS: &[(&str, &str, &str, &str)] = &[
        (
            "GSI config: ",
            ". Enable -gamestateintegration in Steam and restart Dota yourself. Waiting for packets.",
            "Конфигурация GSI: ",
            ". Включите -gamestateintegration в Steam и перезапустите Dota. Ожидание игровых данных.",
        ),
        (
            "GSI config installed: ",
            ". Enable -gamestateintegration and restart Dota yourself.",
            "Установлена конфигурация GSI: ",
            ". Включите -gamestateintegration и перезапустите Dota.",
        ),
        (
            "Waiting for GSI. Config not installed: ",
            ". Use Install GSI after setting DOKA_DOTA_DIR if needed.",
            "Ожидание игровых данных. Конфигурация не установлена: ",
            ". При необходимости укажите DOKA_DOTA_DIR и установите GSI в настройках.",
        ),
        (
            "Model reached the ",
            " token limit before completion. Increase the limit or disable thinking if supported.",
            "Достигнут лимит в ",
            " токенов. Увеличьте лимит или отключите рассуждения, если модель это поддерживает.",
        ),
        (
            "Server returned an empty final answer (finish_reason=",
            "). Check the thinking budget or response format.",
            "Сервер вернул пустой ответ (finish_reason=",
            "). Проверьте лимит рассуждений и формат ответа.",
        ),
        (
            "AI server returned HTTP ",
            ". Disable tools in Settings if unsupported.",
            "Сервер ИИ вернул HTTP ",
            ". Если инструменты не поддерживаются, отключите их в настройках.",
        ),
        ("AI server returned HTTP ", "", "Сервер ИИ вернул HTTP ", ""),
        (
            "CLI exited with ",
            ". Check account authorization and selected model.",
            "CLI завершился с кодом ",
            ". Проверьте авторизацию и выбранную модель.",
        ),
        (
            "Tray unavailable: ",
            ". Closing the window will minimize it.",
            "Трей недоступен: ",
            ". При закрытии окно будет свёрнуто.",
        ),
        (
            "STORAGE ERROR: ",
            ". Packet was NOT acknowledged as saved.",
            "Ошибка записи: ",
            ". Сохранение пакета не подтверждено.",
        ),
        (
            "Daemon disconnected: ",
            "",
            "Соединение с агентом прервано: ",
            "",
        ),
        (
            "Nonstandard map excluded: ",
            "",
            "Нестандартная карта пропущена: ",
            "",
        ),
        ("Overlay settings: ", "", "Настройки оверлея: ", ""),
        ("Alt+D unavailable: ", "", "Alt+D недоступно: ", ""),
        ("Alt+I unavailable: ", "", "Alt+I недоступно: ", ""),
        (
            "Global hotkeys unavailable: ",
            "",
            "Глобальные сочетания клавиш недоступны: ",
            "",
        ),
        (
            "Unable to save plan: ",
            "",
            "Не удалось сохранить план: ",
            "",
        ),
        (
            "Item prices unavailable: ",
            "",
            "Цены предметов недоступны: ",
            "",
        ),
        ("AI stream error: ", "", "Ошибка потока ИИ: ", ""),
    ];
    for &(prefix, suffix, before, after) in PATTERNS {
        if let Some(detail) = message
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
        {
            return format!("{before}{}{after}", diagnostic(language, detail));
        }
    }
    if let Some((head, detail)) = message.split_once(": ")
        && let Some(text) = static_message(head)
    {
        return format!("{text}: {}", diagnostic(language, detail));
    }
    message.to_owned()
}

fn static_message(message: &str) -> Option<&'static str> {
    Some(match message {
        "Recording local bot/test game (synthetic local match ID)." => {
            "Идёт запись локального матча с ботами."
        }
        "Recording. Native GSI may not report lobby type/mode; public classification is heuristic." => {
            "Идёт запись. Тип лобби и режим могут отсутствовать в данных Dota."
        }
        "Recording paused" => "Запись приостановлена",
        "Waiting for GSI" => "Ожидание игровых данных",
        "Daemon connection worker stopped" => "Соединение с агентом остановлено",
        "An older daemon is running. Quit the agent and launch the updated binary." => {
            "Работает предыдущая версия агента. Выйдите из приложения через трей и запустите обновлённый dk2b."
        }
        "Not a Dota 2 GSI packet" => "Полученный пакет не относится к Dota 2",
        "Waiting for an active local bot/test match (menu excluded)" => {
            "Ожидание начала локального матча с ботами"
        }
        "Invalid online match ID" => "Некорректный ID сетевого матча",
        "Custom game excluded" => "Пользовательские игры исключены из записи",
        "Only the local player's active match is recorded (spectators excluded)" => {
            "Запись доступна только для собственного матча игрока"
        }
        "No local player Steam ID; spectator payload excluded" => {
            "Нет Steam ID игрока. Данные наблюдателя пропущены"
        }
        "Player differs from GSI provider; spectating excluded" => {
            "Получены данные другого игрока. Наблюдение пропущено"
        }
        "Player differs from local Steam login; spectating excluded" => {
            "Аккаунт игрока отличается от локального аккаунта Steam"
        }
        "Replay/demo match excluded" => "Демонстрации и повторы исключены из записи",
        "Private, practice or unsupported lobby excluded" => {
            "Приватное, тренировочное или неподдерживаемое лобби пропущено"
        }
        "Custom, tutorial or unsupported game mode excluded" => {
            "Пользовательский, учебный или неподдерживаемый режим пропущен"
        }
        "Invalid game clock" => "Некорректное игровое время",
        "Invalid review clock" => "Некорректное время снимка",
        "Could not prepare the recorded match timeline" => {
            "Не удалось подготовить шкалу событий матча"
        }
        "Invalid command" => "Неизвестная команда",
        "Selected snapshot does not belong to this match" => {
            "Выбранный снимок относится к другому матчу"
        }
        "Cannot determine the local application data directory" => {
            "Не удалось определить локальную папку приложения"
        }
        "Dota 2 not found. Set DOKA_DOTA_DIR to the 'dota 2 beta' directory, or DOKA_STEAM_DIR to the Steam directory" => {
            "Dota 2 не найдена. Укажите папку «dota 2 beta» в DOKA_DOTA_DIR или папку Steam в DOKA_STEAM_DIR"
        }
        "AI request not found" => "Запрос ИИ не найден",
        "A request is already running for this match. Wait or cancel it." => {
            "ИИ уже отвечает на вопрос по этому матчу. Дождитесь ответа или отмените запрос."
        }
        "URL must use HTTP or HTTPS" => "Адрес должен начинаться с http:// или https://",
        "Question must contain 1 to 16000 bytes" => {
            "Размер вопроса должен быть от 1 до 16 000 байт"
        }
        "Invalid request ID" => "Некорректный идентификатор запроса",
        "Request ID already belongs to another question" => {
            "Этот идентификатор уже используется для другого вопроса"
        }
        "AI stream fragment exceeds size limit" => {
            "Часть потокового ответа превысила допустимый размер"
        }
        "Answer exceeds the 256 KB limit" => "Ответ превышает лимит в 256 КБ",
        "No saved data for this match. Wait for GSI data or select a recorded match." => {
            "Для матча пока нет записанных данных. Дождитесь пакета GSI или выберите сохранённый матч."
        }
        "The agent stopped during generation. Partial text is saved; retry is available." => {
            "Агент остановился во время ответа. Полученный текст сохранён. Запрос можно повторить."
        }
        "AI is disabled. Enable it and save settings." => {
            "ИИ выключен. Включите его и сохраните настройки."
        }
        "No model configured." => "Выберите модель в настройках.",
        "AI queue is full (8 requests). Wait or cancel a request, then retry." => {
            "Очередь ИИ заполнена (8 запросов). Дождитесь ответа или отмените один из запросов."
        }
        "Request cancelled by the user or agent shutdown. Partial text is saved." => {
            "Запрос прерван. Полученная часть ответа сохранена."
        }
        "Internal AI task error. Partial text is saved; retry is available." => {
            "Ошибка во время генерации. Полученный текст сохранён. Запрос можно повторить."
        }
        "The 10-minute timeout expired. Partial text is saved; retry is available." => {
            "Время ожидания истекло через 10 минут. Полученный текст сохранён. Запрос можно повторить."
        }
        "Request is still running; cancel it first" => {
            "Ответ ещё генерируется. Для повтора сначала отмените запрос"
        }
        "Request completed or not found" => "Запрос завершён или не найден",
        "AI job registry unavailable" => "Список активных запросов ИИ недоступен",
        "Invalid AI server URL" => "Некорректный адрес сервера ИИ",
        "Invalid AI server response" => "Некорректный ответ сервера ИИ",
        "AI server request failed after reconnection" => {
            "Не удалось получить ответ после повторного подключения к серверу ИИ"
        }
        "AI response stream disconnected" => "Поток ответа ИИ прервался",
        "Invalid UTF-8 in AI stream" => "Поток ответа ИИ содержит некорректный UTF-8",
        "Invalid JSON in SSE stream" => "Поток ответа содержит некорректный JSON",
        "AI server returned neither JSON nor SSE" => {
            "Формат ответа сервера отличается от JSON и SSE"
        }
        "Stream closed without a completion marker. Partial text is saved." => {
            "Поток закрылся до завершения ответа. Полученный текст сохранён."
        }
        "Server content_filter stopped the answer. Partial text is saved." => {
            "Фильтр провайдера остановил ответ. Полученный текст сохранён."
        }
        "Server requested disabled tools" => "Сервер запросил отключённые инструменты",
        "Model requested more than four tools in one round" => {
            "Модель запросила слишком много инструментов за один раз"
        }
        "Tool round limit reached. Narrow the question; partial text and tool results are saved." => {
            "Достигнут лимит обращений к инструментам. Уточните вопрос. Полученный текст и результаты сохранены."
        }
        "No CLI executable configured" => "Не указан путь к программе CLI",
        "Not a CLI provider" => "Выбранный провайдер не использует CLI",
        "CLI stdin unavailable" => "Недоступен стандартный ввод CLI",
        "CLI stdout unavailable" => "Недоступен стандартный вывод CLI",
        "CLI stderr unavailable" => "Недоступен поток ошибок CLI",
        "CLI did not emit JSONL; check its version and output format" => {
            "Программа CLI не вернула JSONL. Проверьте версию и формат вывода"
        }
        "CLI ended without a final JSON response. Check provider authorization." => {
            "CLI завершился без итогового ответа JSON. Проверьте авторизацию провайдера."
        }
        "CLI model did not return the answer/tool_calls object" => {
            "CLI не вернул объект с ответом или вызовами инструментов"
        }
        "CLI returned an empty answer" => "CLI вернул пустой ответ",
        "CLI ended without an answer" => "CLI завершился без ответа",
        "CLI ended without a plan" => "CLI завершился без плана развития",
        "CLI JSON line exceeds the size limit" => "Строка JSON от CLI превысила допустимый размер",
        "CLI answer too large" => "Ответ CLI слишком велик",
        "Too many tool calls" => "Превышено число вызовов инструментов",
        "Tool arguments too large" => "Аргументы инструмента слишком велики",
        "AI response has no message/delta" => "В ответе сервера отсутствует сообщение",
        "Daemon websocket handshake failed" => {
            "Не удалось установить соединение WebSocket с агентом"
        }
        _ => return overlay_errors::russian(message),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn localizes_application_errors_and_keeps_provider_details_and_paths() {
        assert_eq!(
            diagnostic(
                Language::Russian,
                "AI server returned HTTP 401: invalid_api_key"
            ),
            "Сервер ИИ вернул HTTP 401: invalid_api_key"
        );
        let error = r"Cannot start C:\Program Files\my-cli.exe. Install the CLI, sign in and verify the executable path.: Access denied";
        let translated = diagnostic(Language::Russian, error);
        assert!(translated.contains(r"C:\Program Files\my-cli.exe"));
        assert!(translated.contains("Проверьте") || translated.contains("проверьте"));
        assert!(translated.ends_with("Access denied"));
        assert_eq!(diagnostic(Language::English, error), error);
    }
}
