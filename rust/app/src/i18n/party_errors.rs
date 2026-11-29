pub(super) fn russian(message: &str) -> Option<&'static str> {
    Some(match message {
        "Invalid iroh Endpoint ID" => "Некорректный Endpoint ID",
        "Invalid saved party identity key length" => "Повреждён сохранённый ключ агента",
        "Could not open party endpoint" => "Не удалось запустить сетевое соединение пати",
        "Cannot contact this endpoint itself"
        | "This is your own endpoint"
        | "Cannot connect to your own endpoint" => "Это ваш собственный Endpoint ID",
        "Party request queue is busy" => "Очередь сетевых запросов занята",
        "Party endpoint has closed" => "Соединение пати закрыто",
        "Party connection timed out" => "Истекло время подключения к напарнику",
        "Party request timed out" => "Напарник не успел ответить",
        "Too many pending messages for this peer" => {
            "У напарника слишком много ожидающих сообщений"
        }
        "Player is already in the party" => "Игрок уже в пати",
        "Contact list is full" => "Список напарников заполнен",
        "Party is full" => "Пати заполнена",
        "All party slots are occupied or invited" => {
            "Все места заняты игроками или действующими приглашениями"
        }
        "Enter a nickname of 1–48 characters" => "Введите ник длиной от 1 до 48 символов",
        "Missing peer" => "Укажите напарника",
        "Invitation has expired" => "Приглашение больше не действует",
        "Leave your current party first" => "Сначала выйдите из текущей пати",
        "Invalid peer profile" => "Некорректный профиль напарника",
        "Party service stopped" => "Сетевая служба пати остановлена",
        "Party endpoint closed" => "Сетевое соединение пати закрыто",
        "Could not read saved party" => "Не удалось прочитать сохранённую пати",
        "Leave the party before changing your endpoint ID" => {
            "Перед сменой Endpoint ID выйдите из пати"
        }
        "Choose a saved contact or party member" => {
            "Выберите сохранённого напарника или участника пати"
        }
        "Ping is already pending" => "Агент уже ожидает ответа на проверку связи",
        "Ping timed out" => "Напарник не ответил за отведённое время",
        "Network is busy, retry shortly" => "Сеть занята. Попробуйте ещё раз",
        "Peer did not confirm the ping" => "Агент напарника не подтвердил проверку связи",
        _ => return None,
    })
}
