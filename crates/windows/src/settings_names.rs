//! What Windows calls its Settings pages in Portuguese, Spanish, French and German, so that people find them by the
//! names they see on their PC. Tinycast reads such names from macOS; Windows keeps its own where programs can't
//! reach them, so these were written by hand. Several names for one page are separated by `|`.

/// Address, then the names in `pt`, `es`, `fr` and `de`. Empty where the English name is used too.
#[rustfmt::skip]
const NAMES: &[(&str, [&str; 4])] = &[
    ("display", ["Ecrã|Tela", "Pantalla", "Affichage|Écran", "Anzeige|Bildschirm"]),
    ("nightlight", ["Luz noturna", "Luz nocturna", "Éclairage nocturne", "Nachtmodus"]),
    ("display-advancedgraphics", ["Gráficos|Elementos gráficos", "Gráficos", "Graphiques", "Grafik"]),
    ("sound", ["Som", "Sonido", "Son", "Sound|Ton"]),
    ("apps-volume", ["Misturador de volume|Misturador de som", "Mezclador de volumen", "Mélangeur de volume", "Lautstärkemixer"]),
    ("sound-devices", ["Dispositivos de som", "Dispositivos de sonido", "Périphériques audio", "Audiogeräte"]),
    ("notifications", ["Notificações", "Notificaciones", "Notifications", "Benachrichtigungen"]),
    ("quiethours", ["Assistente de concentração|Não incomodar|Foco", "Asistente de concentración|No molestar", "Assistant de concentration|Ne pas déranger", "Benachrichtigungsassistent|Nicht stören|Fokus"]),
    ("powersleep", ["Energia e suspensão|Alimentação e bateria", "Inicio/apagado y suspensión|Energía y batería", "Alimentation et mise en veille|Alimentation et batterie", "Netzbetrieb und Energiesparen|Energie"]),
    ("batterysaver", ["Poupança de bateria|Economia de bateria", "Ahorro de batería", "Économiseur de batterie", "Stromsparmodus"]),
    ("storagesense", ["Armazenamento", "Almacenamiento", "Stockage", "Speicher"]),
    ("storagepolicies", ["Sensor de armazenamento", "Sensor de almacenamiento", "Assistant Stockage", "Speicheroptimierung"]),
    ("disksandvolumes", ["Discos e volumes", "Discos y volúmenes", "Disques et volumes", "Datenträger und Volumes"]),
    ("multitasking", ["Multitarefa", "Multitarea", "Multitâche", "Multitasking"]),
    ("tabletmode", ["Modo tablet", "Modo tableta", "Mode tablette", "Tabletmodus"]),
    ("project", ["Projetar neste PC", "Proyección en este equipo", "Projection sur ce PC", "Projizieren auf diesen PC"]),
    ("remotedesktop", ["Ambiente de Trabalho Remoto|Área de Trabalho Remota", "Escritorio remoto", "Bureau à distance", "Remotedesktop"]),
    ("clipboard", ["Área de transferência", "Portapapeles", "Presse-papiers", "Zwischenablage"]),
    ("about", ["Acerca de|Sobre", "Acerca de", "Informations système|À propos de", "Info|Systeminformationen"]),
    ("bluetooth", ["Bluetooth e dispositivos", "Bluetooth y dispositivos", "Bluetooth et appareils", "Bluetooth und Geräte"]),
    ("printers", ["Impressoras e scanners|Impressoras e digitalizadores", "Impresoras y escáneres", "Imprimantes et scanners", "Drucker und Scanner"]),
    ("mobile-devices", ["Dispositivos móveis|Vincular ao Celular", "Dispositivos móviles|Enlace Móvil", "Appareils mobiles|Mobile connecté", "Mobile Geräte|Smartphone-Link"]),
    ("camera", ["Câmaras|Câmeras", "Cámaras", "Caméras", "Kameras"]),
    ("mousetouchpad", ["Rato|Mouse", "Mouse|Ratón", "Souris", "Maus"]),
    ("devices-touchpad", ["Touchpad", "Panel táctil", "Pavé tactile", "Touchpad"]),
    ("typing", ["Escrita|Digitação", "Escritura", "Saisie", "Eingabe"]),
    ("pen", ["Caneta e Windows Ink", "Lápiz y Windows Ink", "Stylet et Windows Ink", "Stift und Windows Ink"]),
    ("autoplay", ["Reprodução Automática", "Reproducción automática", "Exécution automatique", "Automatische Wiedergabe"]),
    ("network-status", ["Rede e Internet", "Red e Internet", "Réseau et Internet", "Netzwerk und Internet"]),
    ("network-wifi", ["", "", "", "WLAN"]),
    ("network-wifisettings", ["Redes conhecidas|Gerenciar redes conhecidas", "Administrar redes conocidas", "Gérer les réseaux connus", "Bekannte Netzwerke verwalten"]),
    ("network-ethernet", ["Rede com fios", "Red cableada", "Réseau câblé", "Kabelnetzwerk|LAN"]),
    ("network-mobilehotspot", ["Hotspot móvel", "Zona con cobertura inalámbrica móvil", "Point d’accès sans fil mobile", "Mobiler Hotspot"]),
    ("network-airplanemode", ["Modo de avião|Modo avião", "Modo avión", "Mode avion", "Flugzeugmodus"]),
    ("network-proxy", ["", "", "Serveur proxy", "Proxyserver"]),
    ("network-advancedsettings", ["Definições de rede avançadas|Configurações de rede avançadas", "Configuración de red avanzada", "Paramètres réseau avancés", "Erweiterte Netzwerkeinstellungen"]),
    ("personalization", ["Personalização", "Personalización", "Personnalisation", "Personalisierung"]),
    ("personalization-background", ["Fundo|Tela de fundo|Imagem de fundo", "Fondo", "Arrière-plan|Fond d’écran", "Hintergrund"]),
    ("personalization-colors", ["Cores", "Colores", "Couleurs", "Farben"]),
    ("themes", ["Temas", "Temas", "Thèmes", "Designs"]),
    ("lockscreen", ["Ecrã de bloqueio|Tela de bloqueio", "Pantalla de bloqueo", "Écran de verrouillage", "Sperrbildschirm"]),
    ("personalization-start", ["Menu Iniciar", "Menú Inicio", "Menu Démarrer|Accueil", "Startmenü"]),
    ("taskbar", ["Barra de tarefas", "Barra de tareas", "Barre des tâches", "Taskleiste"]),
    ("fonts", ["Tipos de letra|Fontes", "Fuentes", "Polices", "Schriftarten"]),
    ("personalization-lighting", ["Iluminação Dinâmica", "Iluminación dinámica", "Éclairage dynamique", "Dynamische Beleuchtung"]),
    ("appsfeatures", ["Aplicações instaladas|Aplicativos instalados|Aplicações e funcionalidades", "Aplicaciones instaladas|Aplicaciones y características", "Applications installées|Applications et fonctionnalités", "Installierte Apps|Apps und Features"]),
    ("defaultapps", ["Aplicações predefinidas|Aplicativos padrão", "Aplicaciones predeterminadas", "Applications par défaut", "Standard-Apps"]),
    ("startupapps", ["Aplicações de arranque|Inicialização|Arranque", "Aplicaciones de inicio|Inicio", "Applications de démarrage|Démarrage", "Autostart"]),
    ("optionalfeatures", ["Funcionalidades opcionais|Recursos opcionais", "Características opcionales", "Fonctionnalités facultatives", "Optionale Features"]),
    ("appsforwebsites", ["Aplicações para sites|Aplicativos para sites", "Aplicaciones para sitios web", "Applications pour les sites web", "Apps für Websites"]),
    ("videoplayback", ["Reprodução de vídeo", "Reproducción de vídeo", "Lecture vidéo", "Videowiedergabe"]),
    ("yourinfo", ["As suas informações|Suas informações", "Tu información", "Vos informations", "Ihre Infos"]),
    ("emailandaccounts", ["E-mail e contas|Email e contas", "Correo electrónico y cuentas", "E-mail et comptes", "E-Mail und Konten"]),
    ("signinoptions", ["Opções de início de sessão|Opções de entrada", "Opciones de inicio de sesión", "Options de connexion", "Anmeldeoptionen"]),
    ("otherusers", ["Outros utilizadores|Outros usuários", "Otros usuarios", "Autres utilisateurs", "Andere Benutzer"]),
    ("sync", ["Cópia de Segurança do Windows|Backup do Windows", "Copia de seguridad de Windows", "Sauvegarde Windows", "Windows-Sicherung"]),
    ("workplace", ["Aceder a trabalho ou escola|Acessar trabalho ou escola", "Obtener acceso a trabajo o escuela", "Accès Professionnel ou Scolaire", "Auf Arbeits- oder Schulkonto zugreifen"]),
    ("dateandtime", ["Data e hora", "Fecha y hora", "Date et heure", "Datum und Uhrzeit"]),
    ("regionlanguage", ["Idioma", "Idioma", "Langue", "Sprache"]),
    ("regionformatting", ["Região", "Región", "Région", "Region"]),
    ("speech", ["Voz|Fala", "Voz", "Voix", "Spracherkennung"]),
    ("gaming-gamebar", ["Barra de Jogos", "Barra de juegos", "Barre de jeux", "Spielleiste"]),
    ("gaming-gamedvr", ["Capturas", "Capturas", "Captures", "Aufzeichnungen"]),
    ("gaming-gamemode", ["Modo de Jogo", "Modo de juego", "Mode jeu", "Spielmodus"]),
    ("easeofaccess-display", ["Tamanho do texto", "Tamaño del texto", "Taille du texte", "Textgröße"]),
    ("easeofaccess-visualeffects", ["Efeitos visuais", "Efectos visuales", "Effets visuels", "Visuelle Effekte"]),
    ("easeofaccess-mousepointer", ["Ponteiro do rato e toque|Ponteiro do mouse e toque", "Puntero del mouse y entrada táctil", "Pointeur de la souris et interaction tactile", "Mauszeiger und Toucheingabe"]),
    ("easeofaccess-cursor", ["Cursor de texto", "Cursor de texto", "Curseur de texte", "Textcursor"]),
    ("easeofaccess-magnifier", ["Lupa", "Lupa", "Loupe", "Bildschirmlupe"]),
    ("easeofaccess-colorfilter", ["Filtros de cor", "Filtros de color", "Filtres de couleur", "Farbfilter"]),
    ("easeofaccess-highcontrast", ["Temas de contraste|Alto contraste", "Temas de contraste|Contraste alto", "Thèmes à contraste élevé", "Kontrastdesigns|Hoher Kontrast"]),
    ("easeofaccess-narrator", ["Narrador", "Narrador", "Narrateur", "Sprachausgabe"]),
    ("easeofaccess-audio", ["Áudio mono", "Audio mono", "Audio mono", "Monoaudio"]),
    ("easeofaccess-closedcaptioning", ["Legendas", "Subtítulos", "Sous-titres", "Untertitel"]),
    ("easeofaccess-speechrecognition", ["Acesso por voz", "Acceso por voz", "Accès vocal", "Sprachzugriff"]),
    ("easeofaccess-keyboard", ["Teclado", "Teclado", "Clavier", "Tastatur"]),
    ("search-permissions", ["Permissões de pesquisa", "Permisos de búsqueda", "Autorisations de recherche", "Suchberechtigungen"]),
    ("search", ["Pesquisar no Windows|Pesquisando no Windows", "Búsqueda en Windows", "Recherche dans Windows", "Windows durchsuchen"]),
    ("privacy", ["Privacidade", "Privacidad", "Confidentialité", "Datenschutz"]),
    ("privacy-location", ["Localização", "Ubicación", "Localisation|Emplacement", "Standort|Position"]),
    ("privacy-webcam", ["Permissão da câmara|Permissão da câmera", "Permiso de cámara", "Autorisation de la caméra", "Kameraberechtigung"]),
    ("privacy-microphone", ["Microfone", "Micrófono", "Microphone", "Mikrofon"]),
    ("privacy-notifications", ["Acesso a notificações", "Acceso a notificaciones", "Accès aux notifications", "Benachrichtigungszugriff"]),
    ("privacy-broadfilesystemaccess", ["Sistema de ficheiros|Sistema de arquivos", "Sistema de archivos", "Système de fichiers", "Dateisystem"]),
    ("privacy-feedback", ["Diagnóstico e comentários", "Diagnóstico y comentarios", "Diagnostics et commentaires", "Diagnose und Feedback"]),
    ("privacy-activityhistory", ["Histórico de atividades", "Historial de actividad", "Historique des activités", "Aktivitätsverlauf"]),
    ("windowsupdate", ["Atualizações do Windows", "Actualizaciones de Windows", "Mises à jour de Windows", "Windows-Updates"]),
    ("windowsupdate-history", ["Histórico de atualizações", "Historial de actualizaciones", "Historique des mises à jour", "Updateverlauf"]),
    ("windowsupdate-options", ["Opções avançadas", "Opciones avanzadas", "Options avancées", "Erweiterte Optionen"]),
    ("windowsupdate-optionalupdates", ["Atualizações opcionais", "Actualizaciones opcionales", "Mises à jour facultatives", "Optionale Updates"]),
    ("windowsdefender", ["Segurança do Windows", "Seguridad de Windows", "Sécurité Windows", "Windows-Sicherheit"]),
    ("deviceencryption", ["Encriptação do dispositivo|Criptografia do dispositivo", "Cifrado de dispositivo", "Chiffrement de l’appareil", "Geräteverschlüsselung"]),
    ("findmydevice", ["Localizar o meu dispositivo|Localizar meu dispositivo", "Encontrar mi dispositivo", "Localiser mon appareil", "Mein Gerät suchen"]),
    ("activation", ["Ativação", "Activación", "Activation", "Aktivierung"]),
    ("troubleshoot", ["Resolução de problemas|Solução de problemas", "Solucionar problemas", "Résolution des problèmes|Dépannage", "Problembehandlung"]),
    ("recovery", ["Recuperação", "Recuperación", "Récupération", "Wiederherstellung"]),
    ("developers", ["Para programadores|Para desenvolvedores", "Para desarrolladores", "Espace développeurs|Pour les développeurs", "Für Entwickler"]),
];

/// `language` is such as `pt-BR`.
pub(crate) fn local(address: &str, language: &str) -> Vec<String> {
    let language = language.split(['-', '_']).next().unwrap_or_default().to_lowercase();
    let Some(column) = ["pt", "es", "fr", "de"].iter().position(|l| *l == language) else { return vec![] };
    let found = NAMES.iter().find(|n| n.0 == address);
    found.map(|n| n.1[column].split('|').filter(|n| !n.is_empty()).map(Into::into).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_language() {
        assert_eq!(local("display", "pt-PT"), ["Ecrã", "Tela"]);
        assert_eq!(local("mousetouchpad", "de_DE"), ["Maus"]);
        assert!(local("network-wifi", "es-ES").is_empty() && local("display", "en-US").is_empty() && local("display", "").is_empty());
    }

    #[test]
    fn every_name_belongs_to_a_page() {
        for (address, _) in NAMES {
            assert!(crate::settings_pages::address(&format!("settings:{address}")).is_some(), "{address}");
        }
    }
}
