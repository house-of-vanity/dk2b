//! Stable planner diagnostics. Provider-specific error details are kept verbatim.
pub(super) fn russian(message: &str) -> Option<&'static str> {
    Some(match message {
        "Other simulations are running. Retry when one finishes." => {
            "Дождитесь окончания одного из пересчётов и повторите."
        }
        "Simulation request was used for another snapshot"
        | "That simulation belongs to another snapshot"
        | "Simulation request ID already belongs to another cursor" => {
            "Этот запрос относится к другому снимку матча."
        }
        "The simulation stopped unexpectedly" | "The archived planner stopped unexpectedly" => {
            "Архивный пересчёт прервался. Его можно повторить."
        }
        "The agent stopped before the simulation finished. Try again."
        | "Agent stopped during simulation" => {
            "Агент остановился до завершения пересчёта. Нажмите «Пересчитать» ещё раз."
        }
        "The archived planner timed out after 10 minutes" => {
            "Архивный пересчёт превысил лимит в 10 минут."
        }
        "No new purchase options are available at this point" => {
            "Для выбранного момента не удалось подобрать предметы."
        }
        "Selected snapshot falls after the requested time" => {
            "Выбранный снимок сделан позже указанного времени."
        }
        "Selected packet does not belong to this match" => {
            "Выбранный снимок относится к другому матчу."
        }
        "Waiting for the local hero" => "Ожидаем данные о вашем герое",
        "Missing overlay plan" | "Waiting for a purchase plan" => "Ожидаем план покупок",
        "Enable AI in Settings first" | "AI is disabled" => "Включите ИИ в настройках",
        "Waiting for the hero's ability slots" | "Waiting for the hero's active ability slots" => {
            "Ожидаем данные о способностях героя"
        }
        "No current recorded match" => "Сейчас нет записываемого матча",
        "The active match changed" => "Текущий матч сменился",
        "Match ended" => "Матч завершён",
        "Unknown build direction" => "Такого направления развития уже нет",
        "Missing saved purchase plan" => "Сохранённый план покупок не найден",
        "Inventory changed. Pick new options." => "Инвентарь изменился. Подберите другие варианты.",
        "Not enough current purchase options. Pick new options." => {
            "Для текущей ситуации осталось слишком мало вариантов. Повторите подбор."
        }
        "Item prices unavailable or insufficient eligible options. Retry after refreshing the game reference."
        | "Item prices unavailable. Refresh the game reference and retry." => {
            "Недостаточно предметов с известной ценой. Обновите справочник и повторите."
        }
        "The model did not return two eligible purchases with bilingual reasons." => {
            "Модель не вернула два подходящих предмета с пояснениями на обоих языках."
        }
        "The model did not return three distinct bilingual build directions with eligible items." => {
            "Модель не вернула три направления развития с подходящими предметами и переводом."
        }
        "The model did not return two distinct eligible purchases. Try other options." => {
            "Модель не предложила два разных подходящих предмета. Повторите подбор."
        }
        "The model did not return a valid combo." => "Модель вернула некорректную связку.",
        "The proposed combo contains no proactive combat casts. Retry the plan." => {
            "В предложенной связке нет активных боевых заклинаний. Повторите подбор."
        }
        "Combo includes an unknown, repeated or missing spell. Retry the plan." => {
            "В связке пропущена способность, есть повтор или неизвестная способность. Повторите подбор."
        }
        "The plan worker stopped unexpectedly. Retry is available." => {
            "Подбор прерван. Можно попробовать ещё раз."
        }
        "AI plan timed out after 10 minutes." => "Время ожидания плана истекло через 10 минут.",
        "No model configured" => "Выберите модель в настройках",
        "Cannot reach AI provider" => "Не удалось соединиться с ИИ-провайдером",
        "No plan in provider response" => "В ответе ИИ-провайдера нет плана",
        "AI returned an invalid plan. Try again." => {
            "Модель вернула некорректный план. Попробуйте ещё раз."
        }
        "Plan response is too large" => "Ответ с планом слишком большой",
        _ => return None,
    })
}
