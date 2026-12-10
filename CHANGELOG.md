# Historial de cambios

## 1.2.0

- Renombrada la aplicación a Always Spicy y actualizado el icono y los metadatos de Windows.
- Primera ejecución con el flujo «Verificar Spicetify» y detección del idioma de Windows.
- Preparación de paquetes de código fuente y distribución para Windows x64.

## 1.1.0

- El doble clic inicia Spotify o restaura su ventana, y mantiene SpotifyGuard vigilando en segundo plano.
- El aviso de Spicetify aparece al detectar una versión nueva; el primer inicio y las versiones iguales siguen en silencio.
- El doble clic en el icono de bandeja repite la acción de lanzamiento/enfoque.
- Los accesos directos de Inicio y escritorio usan el modo por defecto, sin argumentos, y verifican destino, directorio de trabajo e icono.
- Los errores de instalación o lanzamiento muestran la ruta esperada; cada invocación registra la ruta, el estado del proceso y la decisión.

## 1.0.0

- Primera versión de SpotifyGuard para Windows x64.
- Vigilancia de `Spotify.exe` mediante sondeo Win32 y lectura de la versión PE.
- Regla de silencio por versión, aplazamiento de avisos y comprobación manual.
- Ventana Win32 nativa con barra de progreso en marquesina, estados de éxito y error y cancelación.
- Ejecución de Spicetify en segundo plano con captura de salida y Job Object.
- Icono de bandeja, configuración JSON, estado persistente y registro con rotación.
- Instalador para el perfil actual y acceso directo del menú Inicio.
